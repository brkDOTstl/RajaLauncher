use crate::everything::{self, IndexedChartFile};
use crate::models::{RootSongStat, SongDbStats, SongScanProgressEvent, SongScanSummary};
use chrono::{DateTime, Local};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use zip::ZipArchive;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn is_bms_chart_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "bms" | "bme" | "bml" | "pms" | "bmson"
    )
}

fn norm_path_key(p: &str) -> String {
    p.replace('/', "\\").to_lowercase()
}

/// Reads instant stats directly from `songdata.db` via bundled SQLite.
pub fn get_songdb_stats(game_dir: &Path, bms_roots: &[String]) -> SongDbStats {
    let db_path = game_dir.join("songdata.db");
    let exists = db_path.is_file();
    if !exists {
        return SongDbStats {
            exists: false,
            db_path: db_path.to_string_lossy().to_string(),
            db_size_bytes: 0,
            updated_at: None,
            total_songs: 0,
            total_folders: 0,
            root_stats: bms_roots
                .iter()
                .map(|r| RootSongStat {
                    path: r.clone(),
                    exists: Path::new(r).is_dir(),
                    song_count: 0,
                })
                .collect(),
        };
    }

    let meta = fs::metadata(&db_path).ok();
    let db_size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let updated_at = meta.and_then(|m| m.modified().ok()).map(|t| {
        let dt: DateTime<Local> = t.into();
        dt.format("%Y-%m-%d %H:%M").to_string()
    });

    let Ok(conn) = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return SongDbStats {
            exists: true,
            db_path: db_path.to_string_lossy().to_string(),
            db_size_bytes,
            updated_at,
            total_songs: 0,
            total_folders: 0,
            root_stats: bms_roots
                .iter()
                .map(|r| RootSongStat {
                    path: r.clone(),
                    exists: Path::new(r).is_dir(),
                    song_count: 0,
                })
                .collect(),
        };
    };

    let total_songs: usize = conn
        .query_row("SELECT COUNT(*) FROM song", [], |row| row.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let total_folders: usize = conn
        .query_row("SELECT COUNT(*) FROM folder", [], |row| row.get::<_, i64>(0))
        .unwrap_or(0) as usize;

    // Count songs per bmsroot via fast prefix scan in Rust (one sequential pass over song.path)
    let mut root_counts = vec![0usize; bms_roots.len()];
    let root_prefixes: Vec<String> = bms_roots
        .iter()
        .map(|r| {
            let mut s = norm_path_key(r.trim_end_matches(['\\', '/']));
            s.push('\\');
            s
        })
        .collect();

    if let Ok(mut stmt) = conn.prepare("SELECT path FROM song") {
        if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
            for p in rows.flatten() {
                let low = norm_path_key(&p);
                for (i, pref) in root_prefixes.iter().enumerate() {
                    if low.starts_with(pref) {
                        root_counts[i] += 1;
                        break;
                    }
                }
            }
        }
    }

    let root_stats = bms_roots
        .iter()
        .enumerate()
        .map(|(i, r)| RootSongStat {
            path: r.clone(),
            exists: Path::new(r).is_dir(),
            song_count: root_counts[i],
        })
        .collect();

    SongDbStats {
        exists: true,
        db_path: db_path.to_string_lossy().to_string(),
        db_size_bytes,
        updated_at,
        total_songs,
        total_folders,
        root_stats,
    }
}

/// Multi-threaded Rayon parallel directory scanner fallback (still much faster than single-threaded walks).
fn parallel_scan_charts_in_root(root: &Path) -> Vec<IndexedChartFile> {
    if !root.is_dir() {
        return Vec::new();
    }
    fn walk_dir_parallel(dir: &Path) -> Vec<IndexedChartFile> {
        let Ok(rd) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut subdirs = Vec::new();
        let mut charts = Vec::new();

        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if ft.is_dir() {
                subdirs.push(path);
            } else if ft.is_file() {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    if is_bms_chart_ext(ext) {
                        let mtime_secs = entry
                            .metadata()
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);
                        charts.push(IndexedChartFile {
                            path: path.to_string_lossy().to_string(),
                            mtime_secs,
                        });
                    }
                }
            }
        }

        if !subdirs.is_empty() {
            let nested: Vec<Vec<IndexedChartFile>> = subdirs
                .par_iter()
                .map(|sub| walk_dir_parallel(sub))
                .collect();
            for chunk in nested {
                charts.extend(chunk);
            }
        }
        charts
    }

    walk_dir_parallel(root)
}

fn emit_scan(app: &AppHandle, evt: SongScanProgressEvent) {
    let _ = app.emit("song-scan-progress", evt);
}

fn run_native_songdb_updater(
    app: &AppHandle,
    java_exe: &str,
    game_dir: &Path,
    core_jar_rel: &str,
    bms_roots: &[String],
    target_folders: Option<&[String]>,
    update_all: bool,
    engine_label: &str,
    discovered_files: usize,
    removed_songs: usize,
    started: Instant,
) -> Result<(), String> {
    let temp_dir = std::env::temp_dir().join("raja_launcher_probe");
    fs::create_dir_all(&temp_dir).map_err(|e| format!("Failed to create temp dir: {}", e))?;
    let helpers_jar = crate::java_helpers::ensure_helpers_jar()?;
    let roots_file = temp_dir.join("bms_roots.txt");
    let targets_file = temp_dir.join("changed_folders.txt");

    fs::write(&roots_file, bms_roots.join("\n"))
        .map_err(|e| format!("Failed to write bms_roots.txt: {}", e))?;

    let targets_arg = if let Some(folders) = target_folders {
        fs::write(&targets_file, folders.join("\n"))
            .map_err(|e| format!("Failed to write changed_folders.txt: {}", e))?;
        targets_file.to_string_lossy().to_string()
    } else {
        "__ALL__".to_string()
    };

    let song_db = game_dir.join("songdata.db");
    let song_info = game_dir.join("songinfo.db");
    let core_full = game_dir.join(core_jar_rel);
    let total_folders = target_folders.map(|f| f.len()).unwrap_or(1);
    let cp = format!(
        "{};{}",
        core_full.to_string_lossy(),
        helpers_jar.to_string_lossy()
    );

    let mut cmd = Command::new(java_exe);
    cmd.current_dir(game_dir)
        .arg("-Xmx2048M")
        .arg("-cp")
        .arg(&cp)
        .arg("SongDbUpdaterRunner")
        .arg(&song_db)
        .arg(&song_info)
        .arg(&roots_file)
        .arg(&targets_arg)
        .arg(if update_all { "true" } else { "false" })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch Java song updater: {}", e))?;

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(rest) = line.strip_prefix("RAJA_SONG_PROGRESS|") {
                let parts: Vec<&str> = rest.splitn(3, '|').collect();
                let cur = parts.first().and_then(|s| s.parse().ok()).unwrap_or(0);
                let tot = parts
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(total_folders);
                let msg = parts.get(2).copied().unwrap_or("").to_string();
                emit_scan(
                    app,
                    SongScanProgressEvent {
                        running: true,
                        phase: "update".to_string(),
                        engine: engine_label.to_string(),
                        discovered_files,
                        changed_folders: tot,
                        processed_folders: cur,
                        removed_songs,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        message: msg,
                    },
                );
            }
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("Song updater process wait error: {}", e))?;
    if !status.success() {
        return Err(format!("Native song updater exited with status {}", status));
    }
    Ok(())
}

/// Runs Turbo Incremental Scan (Everything IPC -> SQLite Diff -> Surgical Native Update)
/// or Full Native Rebuild.
pub fn scan_song_library(
    app: &AppHandle,
    java_exe: &str,
    game_dir: &Path,
    core_jar_rel: &str,
    bms_roots: &[String],
    target_root: Option<&str>,
    mode: &str, // "turbo" | "full"
) -> Result<SongScanSummary, String> {
    let started = Instant::now();
    let roots_to_scan: Vec<String> = match target_root {
        Some(r) if !r.trim().is_empty() => vec![r.trim().to_string()],
        _ => bms_roots
            .iter()
            .filter(|r| Path::new(r).is_dir())
            .cloned()
            .collect(),
    };

    if roots_to_scan.is_empty() {
        return Err("No valid BMS root folders configured".to_string());
    }

    // Full native rebuild path
    if mode == "full" || !game_dir.join("songdata.db").is_file() {
        let engine = "native_full";
        emit_scan(
            app,
            SongScanProgressEvent {
                running: true,
                phase: "update".to_string(),
                engine: engine.to_string(),
                discovered_files: 0,
                changed_folders: roots_to_scan.len(),
                processed_folders: 0,
                removed_songs: 0,
                elapsed_ms: 0,
                message: "Running native beatoraja song database scan...".to_string(),
            },
        );

        let target_arg = target_root.map(|r| vec![r.to_string()]);
        run_native_songdb_updater(
            app,
            java_exe,
            game_dir,
            core_jar_rel,
            bms_roots,
            target_arg.as_deref(),
            mode == "full",
            engine,
            0,
            0,
            started,
        )?;

        let elapsed_ms = started.elapsed().as_millis() as u64;
        let msg = format!("Full scan finished in {:.2}s", elapsed_ms as f64 / 1000.0);
        emit_scan(
            app,
            SongScanProgressEvent {
                running: false,
                phase: "done".to_string(),
                engine: engine.to_string(),
                discovered_files: 0,
                changed_folders: roots_to_scan.len(),
                processed_folders: roots_to_scan.len(),
                removed_songs: 0,
                elapsed_ms,
                message: msg.clone(),
            },
        );
        return Ok(SongScanSummary {
            engine: engine.to_string(),
            discovered_files: 0,
            changed_folders: roots_to_scan.len(),
            removed_songs: 0,
            elapsed_ms,
            message: msg,
        });
    }

    // === TURBO INCREMENTAL MODE ===
    // Try auto-starting bundled headless Everything if available and no system Everything is running
    let _ = everything::ensure_bundled_everything(bms_roots);

    emit_scan(
        app,
        SongScanProgressEvent {
            running: true,
            phase: "discover".to_string(),
            engine: "everything".to_string(),
            discovered_files: 0,
            changed_folders: 0,
            processed_folders: 0,
            removed_songs: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message: "Indexing chart files across BMS folders...".to_string(),
        },
    );

    let mut used_everything = true;
    let mut discovered: Vec<IndexedChartFile> = Vec::new();
    for root in &roots_to_scan {
        match everything::query_bms_files(root) {
            Ok(items) => {
                // Guard: if Everything returned 0 items for a non-empty root (e.g. still indexing), fallback!
                let dir_non_empty = fs::read_dir(root)
                    .ok()
                    .and_then(|mut it| it.next())
                    .is_some();
                if items.is_empty() && dir_non_empty {
                    used_everything = false;
                    discovered.extend(parallel_scan_charts_in_root(Path::new(root)));
                } else {
                    discovered.extend(items);
                }
            }
            Err(_) => {
                used_everything = false;
                discovered.extend(parallel_scan_charts_in_root(Path::new(root)));
            }
        }
    }

    let engine = if used_everything {
        "everything"
    } else {
        "parallel_fs"
    };
    let discovered_count = discovered.len();

    emit_scan(
        app,
        SongScanProgressEvent {
            running: true,
            phase: "diff".to_string(),
            engine: engine.to_string(),
            discovered_files: discovered_count,
            changed_folders: 0,
            processed_folders: 0,
            removed_songs: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message: format!(
                "Diffing {} chart files against songdata.db...",
                discovered_count
            ),
        },
    );

    // Phase 2: Diff discovered files against songdata.db
    let db_path = game_dir.join("songdata.db");
    let mut conn = Connection::open(&db_path)
        .map_err(|e| format!("Failed to open songdata.db: {}", e))?;

    let root_prefixes: Vec<String> = roots_to_scan
        .iter()
        .map(|r| {
            let mut s = norm_path_key(r.trim_end_matches(['\\', '/']));
            s.push('\\');
            s
        })
        .collect();

    // Map normalized path -> (original path in DB, date)
    let mut existing: HashMap<String, (String, i64)> = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT path, date FROM song")
            .map_err(|e| format!("Failed to query song table: {}", e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1).unwrap_or(0)))
            })
            .map_err(|e| format!("Failed to iterate song rows: {}", e))?;
        for row in rows.flatten() {
            let low = norm_path_key(&row.0);
            if root_prefixes.iter().any(|pref| low.starts_with(pref)) {
                existing.insert(low, row);
            }
        }
    }

    let mut seen_keys: HashSet<String> = HashSet::with_capacity(discovered_count);
    let mut changed_folder_set: HashSet<String> = HashSet::new();
    let mut changed_folders: Vec<String> = Vec::new();

    for item in &discovered {
        let key = norm_path_key(&item.path);
        seen_keys.insert(key.clone());

        let needs_update = match existing.get(&key) {
            None => true,
            // Allow 2-second FAT/NTFS rounding tolerance
            Some((_, db_date)) => item.mtime_secs > 0 && item.mtime_secs > db_date + 2,
        };

        if needs_update {
            if let Some(parent) = Path::new(&item.path).parent() {
                let parent_str = parent.to_string_lossy().to_string();
                let parent_key = norm_path_key(&parent_str);
                if changed_folder_set.insert(parent_key) {
                    changed_folders.push(parent_str);
                }
            }
        }
    }

    // Collect deleted charts
    let removed_paths: Vec<String> = existing
        .into_iter()
        .filter(|(k, _)| !seen_keys.contains(k))
        .map(|(_, (orig_path, _))| orig_path)
        .collect();
    let removed_count = removed_paths.len();

    // Phase 3: Prune deleted charts in one fast transaction
    if !removed_paths.is_empty() {
        emit_scan(
            app,
            SongScanProgressEvent {
                running: true,
                phase: "prune".to_string(),
                engine: engine.to_string(),
                discovered_files: discovered_count,
                changed_folders: changed_folders.len(),
                processed_folders: 0,
                removed_songs: removed_count,
                elapsed_ms: started.elapsed().as_millis() as u64,
                message: format!("Removing {} deleted chart(s) from songdata.db...", removed_count),
            },
        );
        let tx = conn
            .transaction()
            .map_err(|e| format!("Failed to begin SQLite transaction: {}", e))?;
        {
            let mut del_stmt = tx
                .prepare("DELETE FROM song WHERE path = ?1")
                .map_err(|e| format!("Failed to prepare DELETE: {}", e))?;
            for p in &removed_paths {
                let _ = del_stmt.execute([p]);
            }
        }
        tx.commit()
            .map_err(|e| format!("Failed to commit prune transaction: {}", e))?;
    }
    drop(conn); // Release SQLite file lock before Java updater touches songdata.db

    // Phase 4: Surgically invoke beatoraja's native updater ONLY on changed/new folders!
    if !changed_folders.is_empty() {
        changed_folders.sort();
        run_native_songdb_updater(
            app,
            java_exe,
            game_dir,
            core_jar_rel,
            bms_roots,
            Some(&changed_folders),
            false,
            engine,
            discovered_count,
            removed_count,
            started,
        )?;
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let msg = format!(
        "{} charts verified · {} folder(s) updated · {} removed ({:.2}s via {})",
        discovered_count,
        changed_folders.len(),
        removed_count,
        elapsed_ms as f64 / 1000.0,
        if used_everything {
            "Everything"
        } else {
            "Parallel FS"
        }
    );

    emit_scan(
        app,
        SongScanProgressEvent {
            running: false,
            phase: "done".to_string(),
            engine: engine.to_string(),
            discovered_files: discovered_count,
            changed_folders: changed_folders.len(),
            processed_folders: changed_folders.len(),
            removed_songs: removed_count,
            elapsed_ms,
            message: msg.clone(),
        },
    );

    Ok(SongScanSummary {
        engine: engine.to_string(),
        discovered_files: discovered_count,
        changed_folders: changed_folders.len(),
        removed_songs: removed_count,
        elapsed_ms,
        message: msg,
    })
}

/// Extracts a `.zip` BMS song pack into `target_root` and immediately registers it in `songdata.db`.
pub fn import_song_pack_zip(
    app: &AppHandle,
    java_exe: &str,
    game_dir: &Path,
    core_jar_rel: &str,
    bms_roots: &[String],
    zip_path: &Path,
    target_root: &Path,
) -> Result<SongScanSummary, String> {
    let started = Instant::now();
    let file = File::open(zip_path)
        .map_err(|e| format!("Failed to open archive {}: {}", zip_path.display(), e))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Invalid ZIP archive: {}", e))?;

    // Check if archive has a single top-level directory; if not, wrap in archive stem folder
    let mut top_dirs: HashSet<String> = HashSet::new();
    let mut has_root_files = false;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let name = entry.name().replace('\\', "/");
            let parts: Vec<&str> = name.split('/').filter(|s| !s.is_empty()).collect();
            if parts.len() <= 1 && !entry.is_dir() {
                has_root_files = true;
            } else if let Some(first) = parts.first() {
                top_dirs.insert(first.to_string());
            }
        }
    }

    let extract_base: PathBuf = if !has_root_files && top_dirs.len() == 1 {
        target_root.to_path_buf()
    } else {
        let stem = zip_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "ImportedPack".to_string());
        target_root.join(stem)
    };

    fs::create_dir_all(&extract_base)
        .map_err(|e| format!("Failed to create target folder: {}", e))?;

    let mut extracted_files = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Zip read error: {}", e))?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = extract_base.join(rel);
        if entry.is_dir() {
            let _ = fs::create_dir_all(&out_path);
        } else {
            if let Some(parent) = out_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let mut out_file = File::create(&out_path)
                .map_err(|e| format!("Failed to extract {}: {}", out_path.display(), e))?;
            std::io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("Write error for {}: {}", out_path.display(), e))?;
            extracted_files += 1;
        }
    }

    let scan_target = if !has_root_files && top_dirs.len() == 1 {
        let single = top_dirs.into_iter().next().unwrap();
        extract_base.join(single)
    } else {
        extract_base
    };

    let folder_list = vec![scan_target.to_string_lossy().to_string()];
    run_native_songdb_updater(
        app,
        java_exe,
        game_dir,
        core_jar_rel,
        bms_roots,
        Some(&folder_list),
        false,
        "pack_import",
        extracted_files,
        0,
        started,
    )?;

    let elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(SongScanSummary {
        engine: "pack_import".to_string(),
        discovered_files: extracted_files,
        changed_folders: 1,
        removed_songs: 0,
        elapsed_ms,
        message: format!(
            "Imported {} file(s) into {} ({:.2}s)",
            extracted_files,
            scan_target.display(),
            elapsed_ms as f64 / 1000.0
        ),
    })
}
