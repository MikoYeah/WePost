use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VelaDetectResult {
    pub found: bool,
    pub has_local_storage: bool,
    pub plugin_count: usize,
    pub storage_path: Option<String>,
    pub plugins_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VelaImportResult {
    pub items: HashMap<String, String>,
    pub imported_keys: Vec<String>,
    pub imported_plugins: usize,
}

fn user_home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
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

fn locate_vela_local_storage_db() -> Option<PathBuf> {
    let home = user_home_dir()?;
    let mut candidates = Vec::new();

    #[cfg(target_os = "macos")]
    {
        let webkit_dir = home.join("Library/WebKit/com.vela.apiclient");
        find_files_named(&webkit_dir, "localstorage.sqlite3", 8, &mut candidates);
    }

    #[cfg(target_os = "linux")]
    {
        for rel in [
            ".local/share/com.vela.apiclient",
            ".config/com.vela.apiclient",
        ] {
            find_files_named(&home.join(rel), "localstorage.sqlite3", 8, &mut candidates);
        }
    }

    // Pick the largest database file (most likely the active WebView origin)
    candidates.sort_by_key(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0));
    candidates.pop()
}

fn locate_vela_plugins_dir() -> Option<PathBuf> {
    let home = user_home_dir()?;

    #[cfg(target_os = "macos")]
    let dir = home.join("Library/Application Support/com.vela.apiclient/plugins");

    #[cfg(target_os = "windows")]
    let dir = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("AppData/Roaming"))
        .join("com.vela.apiclient/plugins");

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let dir = home.join(".local/share/com.vela.apiclient/plugins");

    if dir.is_dir() {
        Some(dir)
    } else {
        None
    }
}

fn count_plugins_in_dir(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.path().is_dir() && e.path().join("plugin.json").is_file())
        .count()
}

fn hex_to_bytes(hex: &str) -> Option<Vec<u8>> {
    let clean = hex.trim();
    if clean.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).ok()?;
        let val = u8::from_str_radix(pair, 16).ok()?;
        out.push(val);
        i += 2;
    }
    Some(out)
}

pub fn decode_webkit_storage_value(hex: &str) -> Option<String> {
    let bytes = hex_to_bytes(hex)?;
    if bytes.is_empty() {
        return Some(String::new());
    }
    // WebKit ItemTable stores values as UTF-16LE BLOBs
    if bytes.len() % 2 == 0 {
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        if let Ok(decoded) = String::from_utf16(&u16s) {
            if !decoded.contains('\0') {
                return Some(decoded);
            }
        }
    }
    String::from_utf8(bytes).ok()
}

pub fn map_vela_key_to_wepost(key: &str) -> Option<String> {
    if let Some(rest) = key.strip_prefix("vela.") {
        Some(format!("wepost.{}", rest))
    } else if let Some(rest) = key.strip_prefix("vela_") {
        Some(format!("wepost_{}", rest))
    } else {
        None
    }
}

fn read_vela_sqlite_items(db_path: &Path) -> Result<HashMap<String, String>, String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp_dir = std::env::temp_dir().join(format!(
        "wepost_vela_migrate_{}_{}",
        std::process::id(),
        nonce
    ));
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("Failed to create temp dir: {}", e))?;

    let tmp_db = tmp_dir.join("localstorage.sqlite3");
    fs::copy(db_path, &tmp_db).map_err(|e| {
        let _ = fs::remove_dir_all(&tmp_dir);
        format!("Failed to copy Vela database: {}", e)
    })?;

    // Also copy WAL / SHM files so uncommitted WebKit writes are included
    for suffix in ["-wal", "-shm"] {
        let src_sidecar = PathBuf::from(format!("{}{}", db_path.to_string_lossy(), suffix));
        if src_sidecar.is_file() {
            let dst_sidecar = tmp_dir.join(format!("localstorage.sqlite3{}", suffix));
            let _ = fs::copy(&src_sidecar, &dst_sidecar);
        }
    }

    let output = std::process::Command::new("sqlite3")
        .args([
            "-separator",
            "\t",
            &tmp_db.to_string_lossy(),
            "SELECT key, hex(value) FROM ItemTable WHERE key LIKE 'vela.%' OR key LIKE 'vela_%';",
        ])
        .output();

    let _ = fs::remove_dir_all(&tmp_dir);

    let out = output.map_err(|e| format!("Failed to invoke sqlite3: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "Failed to read Vela storage database: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut items = HashMap::new();
    for line in stdout.lines() {
        let Some((key, hex_val)) = line.split_once('\t') else {
            continue;
        };
        let Some(mapped_key) = map_vela_key_to_wepost(key.trim()) else {
            continue;
        };
        if let Some(decoded) = decode_webkit_storage_value(hex_val) {
            items.insert(mapped_key, decoded);
        }
    }
    Ok(items)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|e| format!("Failed to create directory {}: {}", dst.display(), e))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("Failed to read directory {}: {}", src.display(), e))?;
    for entry in entries.flatten() {
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if s.is_dir() {
            copy_dir_recursive(&s, &d)?;
        } else if s.is_file() {
            fs::copy(&s, &d)
                .map_err(|e| format!("Failed to copy {}: {}", s.display(), e))?;
        }
    }
    Ok(())
}

fn migrate_vela_plugins(app: &AppHandle, src_plugins_dir: &Path) -> Result<usize, String> {
    let dst_plugins_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve WePost data dir: {}", e))?
        .join("plugins");
    fs::create_dir_all(&dst_plugins_dir)
        .map_err(|e| format!("Failed to create WePost plugins dir: {}", e))?;

    let mut migrated = 0usize;
    let entries = fs::read_dir(src_plugins_dir)
        .map_err(|e| format!("Failed to read Vela plugins dir: {}", e))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("plugin.json").is_file() {
            let target = dst_plugins_dir.join(entry.file_name());
            if !target.exists() {
                copy_dir_recursive(&p, &target)?;
                migrated += 1;
            }
        }
    }

    // Merge registry.json entries for newly migrated plugins
    let src_reg_path = src_plugins_dir.join("registry.json");
    let dst_reg_path = dst_plugins_dir.join("registry.json");
    if src_reg_path.is_file() {
        if let Ok(src_raw) = fs::read_to_string(&src_reg_path) {
            if let Ok(src_json) = serde_json::from_str::<serde_json::Value>(&src_raw) {
                let mut dst_json = fs::read_to_string(&dst_reg_path)
                    .ok()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .unwrap_or_else(|| serde_json::json!({ "plugins": {} }));

                if let (Some(src_map), Some(dst_map)) = (
                    src_json.get("plugins").and_then(|v| v.as_object()),
                    dst_json.get_mut("plugins").and_then(|v| v.as_object_mut()),
                ) {
                    for (k, v) in src_map {
                        dst_map.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                    if let Ok(pretty) = serde_json::to_string_pretty(&dst_json) {
                        let _ = fs::write(&dst_reg_path, pretty);
                    }
                }
            }
        }
    }

    Ok(migrated)
}

#[tauri::command]
pub async fn detect_vela_data() -> Result<VelaDetectResult, String> {
    tokio::task::spawn_blocking(|| {
        let db = locate_vela_local_storage_db();
        let plugins_dir = locate_vela_plugins_dir();
        let plugin_count = plugins_dir.as_deref().map(count_plugins_in_dir).unwrap_or(0);
        let has_local_storage = db.is_some();
        Ok(VelaDetectResult {
            found: has_local_storage || plugin_count > 0,
            has_local_storage,
            plugin_count,
            storage_path: db.map(|p| p.to_string_lossy().to_string()),
            plugins_path: plugins_dir.map(|p| p.to_string_lossy().to_string()),
        })
    })
    .await
    .map_err(|e| format!("Detection task failed: {}", e))?
}

#[tauri::command]
pub async fn import_vela_data(
    app: AppHandle,
    include_plugins: Option<bool>,
) -> Result<VelaImportResult, String> {
    let want_plugins = include_plugins.unwrap_or(true);
    tokio::task::spawn_blocking(move || {
        let db = locate_vela_local_storage_db();
        let plugins_dir = locate_vela_plugins_dir();

        if db.is_none() && plugins_dir.is_none() {
            return Err("No local Vela data was found on this computer".to_string());
        }

        let items = if let Some(ref db_path) = db {
            read_vela_sqlite_items(db_path)?
        } else {
            HashMap::new()
        };

        let imported_plugins = if want_plugins {
            if let Some(ref pdir) = plugins_dir {
                migrate_vela_plugins(&app, pdir)?
            } else {
                0
            }
        } else {
            0
        };

        let mut imported_keys: Vec<String> = items.keys().cloned().collect();
        imported_keys.sort();

        Ok(VelaImportResult {
            items,
            imported_keys,
            imported_plugins,
        })
    })
    .await
    .map_err(|e| format!("Import task failed: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf16le_webkit_blobs_and_maps_keys() {
        let hex = "220065006E0076002D006C006F00630061006C002200";
        assert_eq!(decode_webkit_storage_value(hex).as_deref(), Some("\"env-local\""));
        assert_eq!(
            map_vela_key_to_wepost("vela.v3.workspaces").as_deref(),
            Some("wepost.v3.workspaces")
        );
        assert_eq!(
            map_vela_key_to_wepost("vela_codegen_target_v1").as_deref(),
            Some("wepost_codegen_target_v1")
        );
        assert_eq!(map_vela_key_to_wepost("other.key"), None);
    }
}
