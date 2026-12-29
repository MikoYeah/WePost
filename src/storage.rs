use crate::model::{
    AppData, CURRENT_SCHEMA_VERSION, EnvConfig, TreeNode, UiStateSnapshot, WorkspaceRecord,
};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_GIT_IMPORT_DEPTH: usize = 16;

pub fn app_data_dir() -> PathBuf {
    // 1. Explicit enterprise / CI override via WEPOST_DATA_DIR
    if let Ok(custom) = std::env::var("WEPOST_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    // 2. Portable mode: check next to executable (and outside `.app` bundle on macOS)
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        if parent.join("wepost-portable").exists() {
            return parent.join("wepost-data");
        }
        #[cfg(target_os = "macos")]
        if let Some(app_bundle) = exe
            .ancestors()
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
            && let Some(bundle_parent) = app_bundle.parent()
            && bundle_parent.join("wepost-portable").exists()
        {
            return bundle_parent.join("wepost-data");
        }
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.wepost.gpui")
}

pub fn data_file_path() -> PathBuf {
    app_data_dir().join("data.json")
}

pub fn ui_state_file_path() -> PathBuf {
    app_data_dir().join("ui_state.json")
}

/// Cross-process advisory lock file with stale lock cleanup and bounded spin wait.
struct CrossProcessFileLock {
    path: PathBuf,
    acquired: bool,
}

impl CrossProcessFileLock {
    fn acquire(dir: &Path) -> Result<Self, String> {
        let lock_path = dir.join(".wepost.lock");
        let _ = fs::create_dir_all(dir);
        for attempt in 0..40 {
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&lock_path) {
                Ok(mut f) => {
                    let _ = write!(f, "{}", std::process::id());
                    return Ok(Self {
                        path: lock_path,
                        acquired: true,
                    });
                }
                Err(_) => {
                    // Break stale lock older than 15 seconds (e.g. from previous crash)
                    if let Ok(meta) = fs::metadata(&lock_path)
                        && let Ok(modified) = meta.modified()
                        && modified.elapsed().unwrap_or_default() > Duration::from_secs(15)
                    {
                        let _ = fs::remove_file(&lock_path);
                        continue;
                    }
                    if attempt < 39 {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                }
            }
        }
        Err(format!(
            "无法获取数据目录写入锁（{}），可能有其他 WePost 实例正在写入",
            lock_path.display()
        ))
    }
}

impl Drop for CrossProcessFileLock {
    fn drop(&mut self) {
        if self.acquired {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn rename_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(e) => {
                // On Windows, AV scanners or concurrent readers can transiently hold sharing locks.
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(15 * (attempt as u64 + 1)));
                }
            }
        }
    }
    Err(last_err.unwrap())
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

    if let Err(e) = rename_with_retry(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed to commit {}: {e}", target.display()));
    }
    #[cfg(unix)]
    if let Ok(dir_file) = fs::File::open(dir) {
        let _ = dir_file.sync_all();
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

static LAST_STORAGE_WARNINGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn push_storage_warning(msg: String) {
    let lock = LAST_STORAGE_WARNINGS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut list) = lock.lock()
        && list.len() < 16
    {
        list.push(msg);
    }
}

/// Drains startup/storage diagnostics (backup recovery, future schema version, vault issues) for UI banners.
pub fn take_storage_warnings() -> Vec<String> {
    let mut out = crate::vault::take_vault_warnings();
    if let Some(err) = crate::vault::vault_health_error() {
        out.insert(0, err);
    }
    let lock = LAST_STORAGE_WARNINGS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut list) = lock.lock() {
        out.extend(list.drain(..));
    }
    out
}

/// Migrate `AppData` forward cleanly across schema versions and reconcile legacy dual fields.
fn migrate_app_data(data: &mut AppData) -> bool {
    let mut changed = false;
    // Sync legacy `dark_mode` with `theme_mode` if user was on schema v1
    if data.schema_version < CURRENT_SCHEMA_VERSION {
        if data.theme_mode == "dark" {
            data.dark_mode = true;
        } else if data.theme_mode == "light" {
            data.dark_mode = false;
        }
        data.schema_version = CURRENT_SCHEMA_VERSION;
        changed = true;
    }
    changed
}

pub fn history_sidecar_path(dir: &Path) -> PathBuf {
    dir.join("history.jsonl")
}

pub fn trash_sidecar_path(dir: &Path) -> PathBuf {
    dir.join("trash.json")
}

pub fn cookies_sidecar_path(dir: &Path) -> PathBuf {
    dir.join("cookies.json")
}

fn load_sidecars_into(dir: &Path, data: &mut AppData) {
    let h_path = history_sidecar_path(dir);
    if h_path.exists()
        && let Ok(raw) = fs::read_to_string(&h_path)
    {
        let mut entries = Vec::new();
        for line in raw.lines() {
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<crate::model::HistoryEntry>(t) {
                entries.push(entry);
            }
        }
        if !entries.is_empty() || data.history.is_empty() {
            data.history = entries;
        }
    }

    let t_path = trash_sidecar_path(dir);
    if t_path.exists()
        && let Ok(raw) = fs::read_to_string(&t_path)
        && let Ok(items) = serde_json::from_str::<Vec<TreeNode>>(&raw)
    {
        if !items.is_empty() || data.trash.is_empty() {
            data.trash = items;
        }
    }

    let c_path = cookies_sidecar_path(dir);
    if c_path.exists()
        && let Ok(raw) = fs::read_to_string(&c_path)
        && let Ok(items) = serde_json::from_str::<Vec<crate::model::CookieRecord>>(&raw)
    {
        if !items.is_empty() || data.cookies.is_empty() {
            data.cookies = items;
        }
    }
}

static LAST_HISTORY_FP: AtomicU64 = AtomicU64::new(0);
static LAST_TRASH_FP: AtomicU64 = AtomicU64::new(0);
static LAST_COOKIES_FP: AtomicU64 = AtomicU64::new(0);

fn compute_bytes_fp(bytes: &[u8]) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish() | 1
}

/// Persist high-frequency/large `history`, `trash`, and `cookies` to dedicated sidecar files
/// (`history.jsonl`, `trash.json`, `cookies.json`) so `data.json` remains small and fast.
pub fn save_sidecars_to_dir(dir: &Path, data: &AppData) -> Result<(), String> {
    // 1. history.jsonl (one JSON object per line)
    let h_path = history_sidecar_path(dir);
    let mut h_buf = String::new();
    for entry in &data.history {
        if let Ok(line) = serde_json::to_string(entry) {
            h_buf.push_str(&line);
            h_buf.push('\n');
        }
    }
    let h_fp = compute_bytes_fp(h_buf.as_bytes());
    if !h_path.exists() || LAST_HISTORY_FP.load(Ordering::Relaxed) != h_fp {
        write_file_atomic_secure(&h_path, h_buf.as_bytes())?;
        LAST_HISTORY_FP.store(h_fp, Ordering::Relaxed);
    }

    // 2. trash.json
    let t_path = trash_sidecar_path(dir);
    let t_bytes = serde_json::to_vec(&data.trash)
        .map_err(|e| format!("Failed to serialize trash sidecar: {e}"))?;
    let t_fp = compute_bytes_fp(&t_bytes);
    if !t_path.exists() || LAST_TRASH_FP.load(Ordering::Relaxed) != t_fp {
        write_file_atomic_secure(&t_path, &t_bytes)?;
        LAST_TRASH_FP.store(t_fp, Ordering::Relaxed);
    }

    // 3. cookies.json
    let c_path = cookies_sidecar_path(dir);
    let c_bytes = serde_json::to_vec(&data.cookies)
        .map_err(|e| format!("Failed to serialize cookies sidecar: {e}"))?;
    let c_fp = compute_bytes_fp(&c_bytes);
    if !c_path.exists() || LAST_COOKIES_FP.load(Ordering::Relaxed) != c_fp {
        write_file_atomic_secure(&c_path, &c_bytes)?;
        LAST_COOKIES_FP.store(c_fp, Ordering::Relaxed);
    }

    Ok(())
}

fn load_app_data_from_dir(dir: &Path) -> (AppData, bool) {
    let path = dir.join("data.json");
    if path.exists() {
        if let Some(mut parsed) = try_parse_app_data_file(&path) {
            if parsed.schema_version > CURRENT_SCHEMA_VERSION {
                push_storage_warning(format!(
                    "检测到更新版本的数据格式 (schema v{} > v{})，请升级 WePost 以避免字段丢失",
                    parsed.schema_version, CURRENT_SCHEMA_VERSION
                ));
            }
            load_sidecars_into(dir, &mut parsed);
            return (parsed, false);
        }
        // Data file exists but failed to read/parse: quarantine it and recover from newest valid backup.
        quarantine_corrupt_data_file(&path);
        let backup_dir = dir.join("backups");
        for (bname, bpath) in list_backups_in_dir(&backup_dir) {
            if let Some(mut recovered) = try_parse_app_data_file(&bpath) {
                load_sidecars_into(dir, &mut recovered);
                eprintln!(
                    "[WePost storage] Recovered AppData from backup {}",
                    bpath.display()
                );
                push_storage_warning(format!(
                    "主数据文件 data.json 损坏已隔离，已自动从最近备份 `{bname}` 恢复工作区"
                ));
                return (recovered, true);
            }
        }
        push_storage_warning(
            "主数据文件 data.json 损坏且无可用备份，原文件已隔离为 data.json.corrupt.* 并初始化空白工作区".to_string(),
        );
    }
    (AppData::default(), false)
}

pub fn load_app_data() -> AppData {
    let dir = app_data_dir();
    let (mut parsed, recovered_from_backup) = load_app_data_from_dir(&dir);

    // Overlay lightweight ui_state.json if newer than data.json
    let ui_path = dir.join("ui_state.json");
    if ui_path.exists()
        && let Ok(raw_ui) = fs::read_to_string(&ui_path)
        && let Ok(ui) = serde_json::from_str::<UiStateSnapshot>(&raw_ui)
    {
        if !ui.active_workspace_id.is_empty()
            && parsed
                .workspaces
                .iter()
                .any(|w| w.id == ui.active_workspace_id)
        {
            parsed.active_workspace_id = ui.active_workspace_id;
        }
        parsed.open_tabs = ui.open_tabs;
        parsed.active_req_id = ui.active_req_id;
        parsed.expanded_ids = ui.expanded_ids;
        parsed.has_saved_expanded = ui.has_saved_expanded;
        if ui.sidebar_width >= 160.0 {
            parsed.sidebar_width = ui.sidebar_width;
        }
        if (0.15..=0.85).contains(&ui.split_ratio) {
            parsed.split_ratio = ui.split_ratio;
        }
    }

    let migrated = migrate_app_data(&mut parsed);
    let backfilled = backfill_missing_plugin_fields(&mut parsed);
    if (recovered_from_backup || backfilled || migrated)
        && crate::vault::vault_health_error().is_none()
        && parsed.schema_version <= CURRENT_SCHEMA_VERSION
    {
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
static COMMITTED_SEQ: AtomicU64 = AtomicU64::new(0);

/// Atomically writes `data.json` via cross-process lock + secure temp file (0600 on Unix + fsync) + rename,
/// and keeps rolling zero-padded snapshots in `backups/`.
pub fn save_app_data(data: &AppData) -> Result<(), String> {
    if let Some(vault_err) = crate::vault::vault_health_error() {
        return Err(format!("已中止写入以防止密钥损坏覆写凭据: {vault_err}"));
    }
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = app_data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create data dir: {e}"))?;
    let _proc_lock = CrossProcessFileLock::acquire(&dir)?;

    // Write high-frequency large collections to dedicated sidecars (`history.jsonl`, `trash.json`, `cookies.json`)
    save_sidecars_to_dir(&dir, data)?;

    let mut secured = crate::vault::encrypt_app_data_for_disk(data);
    // Keep `data.json` lean by omitting sidecar-backed collections
    secured.history.clear();
    secured.trash.clear();
    secured.cookies.clear();
    let json = serde_json::to_string_pretty(&secured)
        .map_err(|e| format!("Failed to serialize data: {e}"))?;
    let target = data_file_path();
    write_file_atomic_secure(&target, json.as_bytes())?;

    // Keep ui_state.json in sync on full writes too
    let ui_snap = UiStateSnapshot {
        active_workspace_id: data.active_workspace_id.clone(),
        open_tabs: data.open_tabs.clone(),
        active_req_id: data.active_req_id.clone(),
        expanded_ids: data.expanded_ids.clone(),
        has_saved_expanded: data.has_saved_expanded,
        sidebar_width: data.sidebar_width,
        split_ratio: data.split_ratio,
    };
    if let Ok(ui_bytes) = serde_json::to_vec(&ui_snap) {
        let _ = write_file_atomic_secure(&ui_state_file_path(), &ui_bytes);
    }

    // Bump committed seq so older queued async writes will never overwrite this sync write
    let saver = async_saver();
    let sync_seq = saver.seq.fetch_add(1, Ordering::SeqCst) + 1;
    COMMITTED_SEQ.fetch_max(sync_seq, Ordering::SeqCst);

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

/// Persists only the tiny `ui_state.json` snapshot (~1KB) without cloning or re-encrypting `AppData`.
pub fn save_ui_state_async(snapshot: UiStateSnapshot) {
    let saver = async_saver();
    let mut guard = saver.pending_ui.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(snapshot);
    saver.condvar.notify_one();
}

struct AsyncSaveState {
    pending: Mutex<Option<(u64, AppData)>>,
    pending_ui: Mutex<Option<UiStateSnapshot>>,
    in_flight: Mutex<bool>,
    flushing: AtomicBool,
    condvar: Condvar,
    done_condvar: Condvar,
    seq: AtomicU64,
}

static ASYNC_SAVER: OnceLock<Arc<AsyncSaveState>> = OnceLock::new();

fn async_saver() -> &'static Arc<AsyncSaveState> {
    ASYNC_SAVER.get_or_init(|| {
        let state = Arc::new(AsyncSaveState {
            pending: Mutex::new(None),
            pending_ui: Mutex::new(None),
            in_flight: Mutex::new(false),
            flushing: AtomicBool::new(false),
            condvar: Condvar::new(),
            done_condvar: Condvar::new(),
            seq: AtomicU64::new(0),
        });
        let worker_state = Arc::clone(&state);
        let _ = std::thread::Builder::new()
            .name("wepost-storage-writer".to_string())
            .spawn(move || {
                loop {
                    // Wait until either full data or lightweight UI state is queued
                    {
                        let mut guard = worker_state
                            .pending
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        loop {
                            let has_ui = worker_state
                                .pending_ui
                                .lock()
                                .map(|g| g.is_some())
                                .unwrap_or(false);
                            if guard.is_some() || has_ui {
                                break;
                            }
                            guard = worker_state
                                .condvar
                                .wait(guard)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                        // Coalesce burst writes for 350ms unless an explicit flush is requested
                        if !worker_state.flushing.load(Ordering::SeqCst) {
                            let (g2, _) = worker_state
                                .condvar
                                .wait_timeout(guard, Duration::from_millis(350))
                                .unwrap_or_else(|e| e.into_inner());
                            drop(g2);
                        }
                    }

                    {
                        let mut busy = worker_state
                            .in_flight
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        *busy = true;
                    }

                    let item = worker_state
                        .pending
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take();
                    if let Some((seq, data)) = item
                        && seq > COMMITTED_SEQ.load(Ordering::SeqCst)
                        && let Err(e) = save_app_data(&data)
                    {
                        eprintln!("[WePost storage] Async save error: {e}");
                    }

                    let ui_item = worker_state
                        .pending_ui
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take();
                    if let Some(ui) = ui_item
                        && let Ok(bytes) = serde_json::to_vec(&ui)
                    {
                        let _ = write_file_atomic_secure(&ui_state_file_path(), &bytes);
                    }

                    {
                        let mut busy = worker_state
                            .in_flight
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        *busy = false;
                        worker_state.done_condvar.notify_all();
                    }
                }
            });
        state
    })
}

/// Non-blocking background persistence via a single persistent debounced writer thread.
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

/// Synchronously flushes any queued background writes (used during clean window close / quit).
pub fn flush_storage() {
    let Some(saver) = ASYNC_SAVER.get() else {
        return;
    };
    saver.flushing.store(true, Ordering::SeqCst);
    saver.condvar.notify_one();
    // Wait for any in-flight background write to finish so we never interleave old/new snapshots
    {
        let mut busy = saver.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while *busy {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            if rem.is_zero() {
                break;
            }
            let (g, _) = saver
                .done_condvar
                .wait_timeout(busy, rem)
                .unwrap_or_else(|e| e.into_inner());
            busy = g;
        }
    }
    let pending_data = saver
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some((seq, data)) = pending_data
        && seq > COMMITTED_SEQ.load(Ordering::SeqCst)
    {
        let _ = save_app_data(&data);
    }
    let pending_ui = saver
        .pending_ui
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(ui) = pending_ui
        && let Ok(bytes) = serde_json::to_vec(&ui)
    {
        let _ = write_file_atomic_secure(&ui_state_file_path(), &bytes);
    }
    saver.flushing.store(false, Ordering::SeqCst);
}

fn is_template_placeholder(v: &str) -> bool {
    let t = v.trim();
    if let Some(inner) = t.strip_prefix("{{").and_then(|s| s.strip_suffix("}}")) {
        !inner.is_empty() && !inner.contains("{{") && !inner.contains("}}")
    } else {
        false
    }
}

pub fn redact_value_for_export(v: &str) -> String {
    let t = v.trim();
    if t.is_empty() || is_template_placeholder(t) {
        v.to_string()
    } else {
        "{{REDACTED}}".to_string()
    }
}

/// Redacts common inline hardcoded secrets (JWTs, sk-/ghp_/AKIA/glpat-/LTAI/AKID/AIza/xoxb- tokens,
/// URL credentials, query secrets, PEM blocks) in bodies/scripts/URLs.
pub fn redact_text_secrets_for_export(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    if raw.contains("-----BEGIN ") && raw.contains("KEY-----") {
        return "{{REDACTED_PRIVATE_KEY}}".to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut prev_sensitive_key = false;
    for token in raw.split_inclusive(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | ',' | ';' | '&' | '=' | ')' | '}' | ']' | '?'
            )
    }) {
        let trimmed = token.trim_end_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | ',' | ';' | '&' | '=' | ')' | '}' | ']' | '?'
                )
        });
        let suffix = &token[trimmed.len()..];

        // Redact embedded URL credentials: `https://user:pass@host` -> `https://{{REDACTED}}@host`
        if let Some(scheme_pos) = trimmed.find("://") {
            let after_scheme = &trimmed[scheme_pos + 3..];
            if let Some(at_pos) = after_scheme.find('@') {
                let auth_part = &after_scheme[..at_pos];
                if auth_part.contains(':')
                    && !auth_part.contains('/')
                    && !is_template_placeholder(auth_part)
                {
                    out.push_str(&trimmed[..scheme_pos + 3]);
                    out.push_str("{{REDACTED}}@");
                    out.push_str(&after_scheme[at_pos + 1..]);
                    out.push_str(suffix);
                    prev_sensitive_key = false;
                    continue;
                }
            }
        }

        let is_secret_tok = trimmed.starts_with("eyJhbGciOi")
            || trimmed.starts_with("sk-proj-")
            || trimmed.starts_with("sk-ant-")
            || (trimmed.starts_with("sk-") && trimmed.len() >= 16)
            || (trimmed.starts_with("ghp_") && trimmed.len() >= 16)
            || (trimmed.starts_with("glpat-") && trimmed.len() >= 16)
            || (trimmed.starts_with("xoxb-") && trimmed.len() >= 20)
            || (trimmed.starts_with("AIza") && trimmed.len() >= 24)
            || (trimmed.starts_with("LTAI") && trimmed.len() >= 16)
            || (trimmed.starts_with("AKID") && trimmed.len() >= 16)
            || (trimmed.starts_with("AKIA") && trimmed.len() == 20);

        if is_secret_tok
            || (prev_sensitive_key && !trimmed.is_empty() && !is_template_placeholder(trimmed))
        {
            out.push_str("{{REDACTED}}");
            out.push_str(suffix);
            prev_sensitive_key = false;
        } else {
            out.push_str(token);
            prev_sensitive_key =
                suffix.starts_with('=') && crate::vault::is_sensitive_env_key(trimmed);
        }
    }
    out
}

pub fn redact_node_for_export(node: &TreeNode) -> TreeNode {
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
        if let Some(s) = auth.aws_secret_key.as_mut() {
            *s = redact_value_for_export(s);
        }
        if let Some(s) = auth.aws_session_token.as_mut() {
            *s = redact_value_for_export(s);
        }
        if let Some(s) = auth.oauth2_pkce_verifier.as_mut() {
            *s = redact_value_for_export(s);
        }
    }
    for h in &mut clean.headers {
        if crate::vault::is_sensitive_header_name(&h.key) {
            h.value = redact_value_for_export(&h.value);
        }
    }
    for p in &mut clean.params {
        if crate::vault::is_sensitive_env_key(&p.key) {
            p.value = redact_value_for_export(&p.value);
        }
    }
    for p in &mut clean.form_params {
        if crate::vault::is_sensitive_env_key(&p.key) {
            p.value = redact_value_for_export(&p.value);
        }
    }
    if let Some(b) = clean.body.as_mut() {
        *b = redact_text_secrets_for_export(b);
    }
    if let Some(s) = clean.pre_script.as_mut() {
        *s = redact_text_secrets_for_export(s);
    }
    if let Some(s) = clean.post_script.as_mut() {
        *s = redact_text_secrets_for_export(s);
    }
    if let Some(ex) = clean.saved_example.as_mut() {
        *ex = redact_text_secrets_for_export(ex);
    }
    clean
}

/// Recursively converts JSON objects to sorted-key order for deterministic Git diffs.
fn canonicalize_json_value(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Object(map) => {
            let sorted: BTreeMap<String, serde_json::Value> = map
                .into_iter()
                .map(|(k, val)| (k, canonicalize_json_value(val)))
                .collect();
            serde_json::Value::Object(sorted.into_iter().collect())
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.into_iter().map(canonicalize_json_value).collect())
        }
        other => other,
    }
}

fn to_deterministic_pretty_json<T: serde::Serialize>(val: &T) -> Result<String, String> {
    let raw = serde_json::to_value(val).map_err(|e| e.to_string())?;
    let canon = canonicalize_json_value(raw);
    serde_json::to_string_pretty(&canon).map_err(|e| e.to_string())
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
        to_deterministic_pretty_json(&safe_envs).map_err(|e| format!("序列化环境失败: {e}"))?;
    fs::write(out_dir.join("environments.json"), envs_json)
        .map_err(|e| format!("写入 environments.json 失败: {e}"))?;

    // Persist workspace shared field notes for team sync via Git
    if !ws.shared_field_notes.is_empty() {
        let notes_json = to_deterministic_pretty_json(&ws.shared_field_notes)
            .map_err(|e| format!("序列化共享字段词典失败: {e}"))?;
        fs::write(out_dir.join("shared_field_notes.json"), notes_json)
            .map_err(|e| format!("写入 shared_field_notes.json 失败: {e}"))?;
    }

    let mut written_files: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut count = 0usize;
    for node in &ws.nodes {
        if node.is_draft == Some(true) {
            continue;
        }
        if !node.is_request() {
            // Preserve folder/collection docs, auth, and scripts in `_folder.json`
            if node.docs.is_some()
                || node.auth.is_some()
                || node.pre_script.is_some()
                || node.post_script.is_some()
            {
                let mut parts = vec![sanitize_filename(&node.name)];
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
                let _ = fs::create_dir_all(&folder);
                if ensure_inside_dir(&canon_out, &folder).is_ok() {
                    let safe_folder = redact_node_for_export(node);
                    if let Ok(meta) = to_deterministic_pretty_json(&safe_folder) {
                        let _ = fs::write(folder.join("_folder.json"), meta);
                    }
                }
            }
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
        let fname = format!(
            "{}_{}.wepost.json",
            sanitize_filename(&node.name),
            id_suffix
        );
        let mut comps = Path::new(&fname).components();
        if !matches!(
            (comps.next(), comps.next()),
            (Some(Component::Normal(_)), None)
        ) {
            return Err(format!("非法导出文件名: {fname}"));
        }

        let safe_node = redact_node_for_export(node);
        let content =
            to_deterministic_pretty_json(&safe_node).map_err(|e| format!("序列化请求失败: {e}"))?;
        let out_file = folder.join(fname);
        fs::write(&out_file, content).map_err(|e| format!("写入文件失败: {e}"))?;
        if let Ok(canon_f) = out_file.canonicalize() {
            written_files.insert(canon_f);
        }
        count += 1;
    }

    // Remove stale `.wepost.json` ghost files from previous exports (never touches `.git` or non-wepost files)
    fn cleanup_stale_wepost_files(
        dir: &Path,
        written: &std::collections::HashSet<PathBuf>,
        depth: usize,
    ) {
        if depth > MAX_GIT_IMPORT_DEPTH {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                if p.file_name().and_then(|s| s.to_str()) == Some(".git") {
                    continue;
                }
                cleanup_stale_wepost_files(&p, written, depth + 1);
            } else if ft.is_file()
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.ends_with(".wepost.json"))
                && let Ok(canon) = p.canonicalize()
                && !written.contains(&canon)
            {
                let _ = fs::remove_file(&p);
            }
        }
    }
    cleanup_stale_wepost_files(out_dir, &written_files, 0);

    Ok(count)
}

/// List rolling backup snapshots (newest first, sorted numerically).
pub fn list_backups() -> Vec<(String, PathBuf)> {
    let backup_dir = app_data_dir().join("backups");
    list_backups_in_dir(&backup_dir)
}

/// Restore `AppData` from a rolling backup file (auto-backing up current `data.json` first).
pub fn restore_backup(path: &Path) -> Result<AppData, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("读取备份失败: {e}"))?;
    let mut parsed: AppData =
        serde_json::from_str(&raw).map_err(|e| format!("解析备份 JSON 失败: {e}"))?;
    let current_data = data_file_path();
    if current_data.exists() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let pre_restore = app_data_dir()
            .join("backups")
            .join(format!("data.pre-restore.{ts}.json"));
        let _ = fs::create_dir_all(app_data_dir().join("backups"));
        let _ = fs::copy(&current_data, &pre_restore);
    }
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
                    // Restore folder metadata (`docs`, `auth`, `pre_script`, `post_script`) from `_folder.json` if present
                    let folder_meta_path = root_dir.join(&accum).join("_folder.json");
                    let meta_node = fs::symlink_metadata(&folder_meta_path)
                        .ok()
                        .filter(|m| !m.file_type().is_symlink() && m.is_file())
                        .and_then(|_| fs::read_to_string(&folder_meta_path).ok())
                        .and_then(|s| serde_json::from_str::<TreeNode>(&s).ok());
                    nodes.push(TreeNode {
                        id: new_fid.clone(),
                        name: meta_node
                            .as_ref()
                            .map(|m| m.name.clone())
                            .filter(|n| !n.trim().is_empty())
                            .unwrap_or_else(|| seg.to_string_lossy().to_string()),
                        node_type: "folder".to_string(),
                        parent_id: Some(parent_id.clone()),
                        method: None,
                        url: None,
                        headers: meta_node
                            .as_ref()
                            .map(|m| m.headers.clone())
                            .unwrap_or_default(),
                        params: vec![],
                        body: None,
                        body_type: None,
                        form_params: vec![],
                        auth: meta_node.as_ref().and_then(|m| m.auth.clone()),
                        plugin_protocol: None,
                        plugin_payload: None,
                        pre_script: meta_node.as_ref().and_then(|m| m.pre_script.clone()),
                        post_script: meta_node.as_ref().and_then(|m| m.post_script.clone()),
                        docs: meta_node.as_ref().and_then(|m| m.docs.clone()),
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
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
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
pub fn import_from_legacy_webview() -> Result<(Vec<WorkspaceRecord>, String, &'static str), String>
{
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

/// Enforce storage quotas on `history` and `trash` before persisting (#368).
pub fn enforce_storage_quotas(data: &mut AppData, max_history: usize, max_trash: usize) {
    if data.history.len() > max_history {
        data.history.truncate(max_history);
    }
    if data.trash.len() > max_trash {
        data.trash.truncate(max_trash);
    }
}

/// Clamp exported filenames for cross-platform safety including Windows `MAX_PATH` (#369).
pub fn clamp_cross_platform_filename(name: &str, max_chars: usize) -> String {
    let cap = max_chars.clamp(16, 120);
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .take(cap)
        .collect();
    let trimmed = cleaned.trim_matches([' ', '.']).to_string();
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed
    }
}

/// Per-workspace sharded persistence (`workspaces/<ws_id>.json`) (#356).
pub fn save_workspace_shard(dir: &Path, ws: &WorkspaceRecord) -> Result<PathBuf, String> {
    let ws_dir = dir.join("workspaces");
    fs::create_dir_all(&ws_dir).map_err(|e| format!("创建工作区分片目录失败: {e}"))?;
    let safe_id: String = ws
        .id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = ws_dir.join(format!("{safe_id}.json"));
    let bytes = serde_json::to_vec_pretty(ws).map_err(|e| format!("序列化工作区分片失败: {e}"))?;
    write_file_atomic_secure(&path, &bytes)?;
    Ok(path)
}

pub fn load_workspace_shard(dir: &Path, ws_id: &str) -> Result<WorkspaceRecord, String> {
    let safe_id: String = ws_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join("workspaces").join(format!("{safe_id}.json"));
    let raw = fs::read_to_string(&path).map_err(|e| format!("读取工作区分片失败: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("解析工作区分片失败: {e}"))
}

/// Git-ignored `.wepost.local.env` secret override loader/writer (#359).
pub fn save_local_env_overrides(
    repo_dir: &Path,
    overrides: &HashMap<String, String>,
) -> Result<PathBuf, String> {
    let path = repo_dir.join(".wepost.local.env");
    let mut lines: Vec<String> = overrides.iter().map(|(k, v)| format!("{k}={v}")).collect();
    lines.sort();
    write_file_atomic_secure(&path, (lines.join("\n") + "\n").as_bytes())?;
    Ok(path)
}

pub fn load_local_env_overrides(repo_dir: &Path) -> HashMap<String, String> {
    let path = repo_dir.join(".wepost.local.env");
    let mut out = HashMap::new();
    let Ok(raw) = fs::read_to_string(&path) else {
        return out;
    };
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            out.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

/// GFS tiered backup retention selector (#362):
/// keeps 5-min snapshots from last hour, hourly snapshots from last 24h, and daily snapshots from last 14 days.
pub fn select_gfs_backups_to_delete(snapshots: &[(PathBuf, u64)], now_secs: u64) -> Vec<PathBuf> {
    let mut sorted = snapshots.to_vec();
    sorted.sort_by(|a, b| b.1.cmp(&a.1)); // newest first
    let mut kept_hours = std::collections::HashSet::new();
    let mut kept_days = std::collections::HashSet::new();
    let mut to_delete = Vec::new();
    for (path, ts) in sorted {
        let age = now_secs.saturating_sub(ts);
        if age <= 3600 {
            continue; // keep all within last 1 hour
        } else if age <= 86400 {
            let h_bucket = ts / 3600;
            if !kept_hours.insert(h_bucket) {
                to_delete.push(path);
            }
        } else if age <= 14 * 86400 {
            let d_bucket = ts / 86400;
            if !kept_days.insert(d_bucket) {
                to_delete.push(path);
            }
        } else {
            to_delete.push(path);
        }
    }
    to_delete
}

/// Salvage valid workspaces and nodes from a partially corrupted `data.json` (#364).
pub fn salvage_corrupt_app_data_json(raw: &str) -> Option<AppData> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let ws_arr = val.get("workspaces")?.as_array()?;
    let mut salvaged_ws = Vec::new();
    for item in ws_arr {
        if let Ok(ws) = serde_json::from_value::<WorkspaceRecord>(item.clone()) {
            salvaged_ws.push(ws);
        } else if let Some(obj) = item.as_object() {
            // Node-level salvage inside a partially corrupt workspace
            let mut nodes = Vec::new();
            if let Some(narr) = obj.get("nodes").and_then(|v| v.as_array()) {
                for n in narr {
                    if let Ok(tn) = serde_json::from_value::<TreeNode>(n.clone()) {
                        nodes.push(tn);
                    }
                }
            }
            if !nodes.is_empty() {
                salvaged_ws.push(WorkspaceRecord {
                    id: obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("salvaged_ws")
                        .to_string(),
                    name: obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Recovered Workspace")
                        .to_string(),
                    disk_path: None,
                    nodes,
                    envs: Vec::new(),
                    active_env_id: String::new(),
                    shared_field_notes: HashMap::new(),
                });
            }
        }
    }
    if salvaged_ws.is_empty() {
        return None;
    }
    let mut app = AppData::default();
    app.active_workspace_id = salvaged_ws[0].id.clone();
    app.workspaces = salvaged_ws;
    Some(app)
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
        assert!(
            imported_nodes
                .iter()
                .any(|n| n.node_type == "folder" && n.name == "Orders")
        );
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

        let has_quarantined = fs::read_dir(&dir).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("data.json.corrupt.")
        });
        assert!(has_quarantined);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saved_proxy_presets_and_unknown_fields_persist_across_restarts() {
        let dir =
            std::env::temp_dir().join(format!("wepost_proxy_persist_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let mut data = AppData::default();
        data.saved_proxy_presets
            .push(crate::model::SavedProxyPreset {
                id: "ssh-1".into(),
                name: "Jumpbox".into(),
                kind: "ssh".into(),
                scheme: "ssh".into(),
                host: "10.0.0.8".into(),
                port: "22".into(),
                username: "ops".into(),
                password: "secret".into(),
            });
        data.extra_fields
            .insert("futureField".into(), serde_json::json!({"ok": true}));

        let json = serde_json::to_string_pretty(&data).unwrap();
        fs::write(dir.join("data.json"), json).unwrap();

        let (loaded, recovered) = load_app_data_from_dir(&dir);
        assert!(!recovered);
        assert_eq!(loaded.saved_proxy_presets.len(), 1);
        assert_eq!(loaded.saved_proxy_presets[0].name, "Jumpbox");
        assert_eq!(loaded.saved_proxy_presets[0].host, "10.0.0.8");
        assert_eq!(
            loaded.extra_fields.get("futureField"),
            Some(&serde_json::json!({"ok": true}))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn request_proxy_overrides_and_live_preset_persist_across_restarts() {
        let dir =
            std::env::temp_dir().join(format!("wepost_req_proxy_persist_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let mut data = AppData::default();
        let req_id = "req-jump-1".to_string();
        data.saved_proxy_presets
            .push(crate::model::SavedProxyPreset {
                id: "ssh-jump-1".into(),
                name: "Test Jumpbox".into(),
                kind: "ssh".into(),
                scheme: "ssh".into(),
                host: "198.51.100.10".into(),
                port: "22".into(),
                username: "ops".into(),
                password: "test-password".into(),
            });
        data.request_proxy_overrides.insert(
            req_id.clone(),
            crate::model::RequestProxyOverride {
                mode: "ssh".into(),
                profile_id: Some("ssh-jump-1".into()),
                ssh_host: "198.51.100.10".into(),
                ssh_port: "22".into(),
                ssh_username: "ops".into(),
                ssh_password: "test-password".into(),
                ..Default::default()
            },
        );

        let secured = crate::vault::encrypt_app_data_for_disk(&data);
        let json = serde_json::to_string_pretty(&secured).unwrap();
        fs::write(dir.join("data.json"), json).unwrap();

        let (mut loaded, recovered) = load_app_data_from_dir(&dir);
        assert!(!recovered);
        let ov = loaded
            .request_proxy_overrides
            .get(&req_id)
            .expect("request_proxy_overrides entry should persist across restarts");
        assert_eq!(ov.mode, "ssh");
        assert_eq!(ov.profile_id.as_deref(), Some("ssh-jump-1"));
        assert_eq!(ov.ssh_host, "198.51.100.10");
        assert_eq!(ov.ssh_port, "22");
        assert_eq!(ov.ssh_username, "ops");
        assert_eq!(ov.ssh_password, "test-password");

        // Editing the preset dynamically updates live resolution without breaking selection
        loaded.saved_proxy_presets[0].host = "198.51.100.20".into();
        loaded.saved_proxy_presets[0].port = "2222".into();
        let resolved = crate::ssh_tunnel::resolve_live_proxy_override(
            loaded.request_proxy_overrides.get(&req_id).unwrap(),
            &loaded.saved_proxy_presets,
        );
        assert_eq!(resolved.mode, "ssh");
        assert_eq!(resolved.ssh_host, "198.51.100.20");
        assert_eq!(resolved.ssh_port, "2222");

        // Direct/inherit mode must never be overridden back to SSH even if stale profile_id exists
        let direct_ov = crate::model::RequestProxyOverride {
            mode: "direct".into(),
            profile_id: Some("ssh-jump-1".into()),
            ..Default::default()
        };
        let resolved_direct =
            crate::ssh_tunnel::resolve_live_proxy_override(&direct_ov, &loaded.saved_proxy_presets);
        assert_eq!(resolved_direct.mode, "direct");

        let _ = fs::remove_dir_all(&dir);
    }
}
