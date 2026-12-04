use crate::models::EverythingStatus;
use crate::runtime::exe_dir;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const BUNDLED_INSTANCE_NAME: &str = "RajaLauncher";

#[derive(Debug, Clone)]
pub struct IndexedChartFile {
    pub path: String,
    pub mtime_secs: i64,
}

/// Directory for the bundled headless Everything portable binary (`./runtime/everything/`).
pub fn bundled_everything_dir() -> PathBuf {
    exe_dir().join("runtime").join("everything")
}

pub fn bundled_everything_exe() -> PathBuf {
    bundled_everything_dir().join("Everything.exe")
}

pub fn find_es_cli() -> Option<PathBuf> {
    let bundled_es = bundled_everything_dir().join("es.exe");
    if bundled_es.is_file() {
        return Some(bundled_es);
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("es.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn check_everything_pipe_exists() -> bool {
    Path::new(r"\\.\pipe\Everything IPC").exists()
        || Path::new(r"\\.\pipe\Everything IPC (1.5a)").exists()
        || Path::new(r"\\.\pipe\Everything IPC (RajaLauncher)").exists()
}

/// Inspects current Everything availability across System Everything, Bundled Headless Everything, and es.exe.
pub fn get_everything_status() -> EverythingStatus {
    let bundled_exe = bundled_everything_exe();
    let bundled_available = bundled_exe.is_file();
    let es_cli_available = find_es_cli().is_some();
    let pipe_detected = check_everything_pipe_exists();

    #[cfg(target_os = "windows")]
    if let Some((_, inst_label)) = win32_ipc::find_everything_hwnd() {
        let is_bundled = inst_label.contains(BUNDLED_INSTANCE_NAME);
        return EverythingStatus {
            mode: if is_bundled {
                "bundled_running".to_string()
            } else {
                "system".to_string()
            },
            instance_name: Some(inst_label.clone()),
            bundled_available,
            bundled_exe_path: bundled_exe.to_string_lossy().to_string(),
            es_cli_available,
            pipe_detected,
            detail: format!("Connected via Everything IPC ({})", inst_label),
        };
    }

    if es_cli_available && pipe_detected {
        return EverythingStatus {
            mode: "es_cli".to_string(),
            instance_name: Some("Everything IPC Pipe".to_string()),
            bundled_available,
            bundled_exe_path: bundled_exe.to_string_lossy().to_string(),
            es_cli_available,
            pipe_detected,
            detail: "Connected via es.exe CLI / Everything 1.5 Pipe".to_string(),
        };
    }

    if bundled_available {
        return EverythingStatus {
            mode: "bundled_stopped".to_string(),
            instance_name: Some(BUNDLED_INSTANCE_NAME.to_string()),
            bundled_available,
            bundled_exe_path: bundled_exe.to_string_lossy().to_string(),
            es_cli_available,
            pipe_detected,
            detail: "Bundled headless Everything ready in runtime/everything/".to_string(),
        };
    }

    EverythingStatus {
        mode: "unavailable".to_string(),
        instance_name: None,
        bundled_available: false,
        bundled_exe_path: bundled_exe.to_string_lossy().to_string(),
        es_cli_available,
        pipe_detected,
        detail: if pipe_detected {
            "Everything 1.5 pipe detected (using parallel Win32 scanner or add es.exe)".to_string()
        } else {
            "Using multi-threaded Rust parallel scanner".to_string()
        },
    }
}

/// Writes a zero-admin, zero-tray headless `Everything-RajaLauncher.ini` configured to folder-index
/// ONLY the user's `bmsroot` folders and ONLY BMS chart extensions, then starts bundled Everything silently.
pub fn ensure_bundled_everything(bms_roots: &[String]) -> Result<EverythingStatus, String> {
    let cur = get_everything_status();
    if cur.mode == "system" || cur.mode == "bundled_running" {
        return Ok(cur);
    }

    let exe = bundled_everything_exe();
    if !exe.is_file() {
        return Err(format!(
            "Bundled Everything.exe not found at {}",
            exe.display()
        ));
    }
    let dir = bundled_everything_dir();
    let ini_path = dir.join(format!("Everything-{}.ini", BUNDLED_INSTANCE_NAME));
    let db_path = dir.join(format!("Everything-{}.db", BUNDLED_INSTANCE_NAME));

    // Filter to existing directories
    let valid_roots: Vec<String> = bms_roots
        .iter()
        .map(|s| s.trim().trim_end_matches('\\').to_string())
        .filter(|s| !s.is_empty() && Path::new(s).is_dir())
        .collect();

    // Everything 1.4/1.5 compatible portable headless folder-indexing config (no admin/service required!)
    let folders_csv = valid_roots
        .iter()
        .map(|r| format!("\"{}\"", r.replace('\\', "\\\\")))
        .collect::<Vec<_>>()
        .join(",");
    let ones_csv = vec!["1"; valid_roots.len()].join(",");
    let zeros_csv = vec!["0"; valid_roots.len()].join(",");

    let ini = format!(
        "[Everything]\r\n\
         app_data=0\r\n\
         show_tray_icon=0\r\n\
         run_as_admin=0\r\n\
         index_as_admin=0\r\n\
         allow_ipc=1\r\n\
         allow_ipc_pipe=1\r\n\
         auto_include_fixed_volumes=0\r\n\
         auto_include_removable_volumes=0\r\n\
         auto_include_fixed_refs_volumes=0\r\n\
         auto_include_removable_refs_volumes=0\r\n\
         index_date_modified=1\r\n\
         fast_date_modified_sort=1\r\n\
         include_only_files=*.bms;*.bme;*.bml;*.pms;*.bmson\r\n\
         folders={folders}\r\n\
         folder_monitor_changes={ones}\r\n\
         folder_buffer_size_list={zeros}\r\n\
         folder_rescan_if_full_list={zeros}\r\n\
         folder_update_types={ones}\r\n",
        folders = folders_csv,
        ones = ones_csv,
        zeros = zeros_csv,
    );
    fs::write(&ini_path, ini)
        .map_err(|e| format!("Failed to write {}: {}", ini_path.display(), e))?;

    let mut cmd = Command::new(&exe);
    cmd.current_dir(&dir)
        .args([
            "-instance",
            BUNDLED_INSTANCE_NAME,
            "-startup",
            "-config",
            &ini_path.to_string_lossy(),
            "-db",
            &db_path.to_string_lossy(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.spawn()
        .map_err(|e| format!("Failed to launch bundled headless Everything: {}", e))?;

    // Wait up to 4 seconds for IPC window to come online
    for _ in 0..40 {
        thread::sleep(Duration::from_millis(100));
        let st = get_everything_status();
        if st.mode == "bundled_running" || st.mode == "system" {
            return Ok(st);
        }
    }

    Ok(get_everything_status())
}

/// Cleanly exits the bundled headless Everything instance (never touches the user's own Everything).
pub fn stop_bundled_everything() {
    let exe = bundled_everything_exe();
    if !exe.is_file() {
        return;
    }
    let mut cmd = Command::new(&exe);
    cmd.args(["-instance", BUNDLED_INSTANCE_NAME, "-exit"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.status();
}

/// Queries all BMS chart files under `root_dir` via Everything IPC (or `es.exe` fallback).
pub fn query_bms_files(root_dir: &str) -> Result<Vec<IndexedChartFile>, String> {
    let norm_root = root_dir.trim().trim_end_matches('\\');
    // Everything search query: exact folder prefix + BMS chart extensions, files only
    let query = format!("\"{}\\\" file: ext:bms;bme;bml;pms;bmson", norm_root);

    #[cfg(target_os = "windows")]
    if let Ok(items) = win32_ipc::query_everything(&query) {
        return Ok(items);
    }

    // Secondary path: es.exe CLI (works over Everything 1.5 Named Pipe as well!)
    if let Some(es) = find_es_cli() {
        if let Ok(items) = query_via_es_cli(&es, norm_root) {
            return Ok(items);
        }
    }

    Err("Everything IPC unavailable".to_string())
}

fn query_via_es_cli(es_exe: &Path, norm_root: &str) -> Result<Vec<IndexedChartFile>, String> {
    // Try default instance first, then 1.5a, then RajaLauncher
    for inst in [None, Some("1.5a"), Some(BUNDLED_INSTANCE_NAME)] {
        let mut cmd = Command::new(es_exe);
        if let Some(name) = inst {
            cmd.args(["-instance", name]);
        }
        cmd.args([
            "-dm",
            "-date-format",
            "2", // FILETIME decimal ticks
            "-full-path-and-name",
            "-tab",
            &format!("\"{}\\\"", norm_root),
            "file:",
            "ext:bms;bme;bml;pms;bmson",
        ]);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut res = Vec::new();
                for line in text.lines() {
                    let line = line.trim_end_matches('\r');
                    if line.is_empty() {
                        continue;
                    }
                    if let Some((ft_str, path)) = line.split_once('\t') {
                        let mtime_secs = ft_str
                            .trim()
                            .parse::<u64>()
                            .ok()
                            .and_then(filetime_to_unix_secs)
                            .unwrap_or(0);
                        res.push(IndexedChartFile {
                            path: path.trim().to_string(),
                            mtime_secs,
                        });
                    }
                }
                return Ok(res);
            }
        }
    }
    Err("es.exe query failed".to_string())
}

/// Converts Windows FILETIME (100-ns intervals since 1601-01-01) to Unix epoch seconds.
pub fn filetime_to_unix_secs(ft: u64) -> Option<i64> {
    const WINDOWS_TICK: u64 = 10_000_000;
    const SEC_TO_UNIX_EPOCH: u64 = 11_644_473_600;
    if ft == 0 || ft == u64::MAX {
        return None;
    }
    let secs = ft / WINDOWS_TICK;
    if secs < SEC_TO_UNIX_EPOCH {
        return None;
    }
    Some((secs - SEC_TO_UNIX_EPOCH) as i64)
}

#[cfg(target_os = "windows")]
mod win32_ipc {
    use super::{filetime_to_unix_secs, IndexedChartFile, BUNDLED_INSTANCE_NAME};
    use std::cell::RefCell;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
        GetMessageW, PostQuitMessage, RegisterClassW, SendMessageW, TranslateMessage,
        HWND_MESSAGE, MSG, WM_COPYDATA, WNDCLASSW,
    };

    const EVERYTHING_IPC_COPYDATA_QUERY2W: usize = 18;
    const EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME: u32 = 0x0000_0004;
    const EVERYTHING_IPC_QUERY2_REQUEST_DATE_MODIFIED: u32 = 0x0000_0040;
    const EVERYTHING_IPC_SORT_PATH_ASCENDING: u32 = 3;
    const REPLY_COPYDATA_MSG: u32 = 0x5241_4A41; // 'RAJA'

    #[repr(C)]
    struct EverythingIpcQuery2 {
        reply_hwnd: u32,
        reply_copydata_message: u32,
        search_flags: u32,
        offset: u32,
        max_results: u32,
        request_flags: u32,
        sort_type: u32,
    }

    #[repr(C)]
    struct EverythingIpcList2 {
        totitems: u32,
        numitems: u32,
        offset: u32,
        request_flags: u32,
        sort_type: u32,
    }

    #[repr(C)]
    struct EverythingIpcItem2 {
        flags: u32,
        data_offset: u32,
    }

    thread_local! {
        static IPC_RESULT: RefCell<Option<Vec<IndexedChartFile>>> = const { RefCell::new(None) };
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn find_everything_hwnd() -> Option<(HWND, String)> {
        let candidates = [
            ("EVERYTHING_TASKBAR_NOTIFICATION", "System Everything"),
            ("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)", "System Everything 1.5a"),
            (
                &format!("EVERYTHING_TASKBAR_NOTIFICATION_({})", BUNDLED_INSTANCE_NAME),
                "Bundled Everything (RajaLauncher)",
            ),
        ];
        for (cls, label) in candidates {
            let wide = to_wide(cls);
            let hwnd = unsafe { FindWindowW(wide.as_ptr(), null()) };
            if !hwnd.is_null() {
                return Some((hwnd, label.to_string()));
            }
        }
        None
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_COPYDATA {
            let cds = &*(lparam as *const COPYDATASTRUCT);
            if cds.dwData == REPLY_COPYDATA_MSG as usize
                && !cds.lpData.is_null()
                && cds.cbData as usize >= std::mem::size_of::<EverythingIpcList2>()
            {
                let base = cds.lpData as *const u8;
                let total_len = cds.cbData as usize;
                let parsed = parse_list2(base, total_len);
                IPC_RESULT.with(|cell| {
                    *cell.borrow_mut() = Some(parsed);
                });
                PostQuitMessage(0);
                return 1;
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe fn parse_list2(base: *const u8, total_len: usize) -> Vec<IndexedChartFile> {
        let list = &*(base as *const EverythingIpcList2);
        let num = list.numitems as usize;
        let items_offset = std::mem::size_of::<EverythingIpcList2>();
        let item_size = std::mem::size_of::<EverythingIpcItem2>();
        if items_offset + num.saturating_mul(item_size) > total_len {
            return Vec::new();
        }
        let items_ptr = base.add(items_offset) as *const EverythingIpcItem2;
        let mut results = Vec::with_capacity(num);

        for i in 0..num {
            let item = &*items_ptr.add(i);
            let mut pos = item.data_offset as usize;
            if pos + 4 > total_len {
                continue;
            }
            // Bit 0x04: EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME -> DWORD char_len + WCHAR[char_len+1]
            let char_len = u32::from_le_bytes(*(base.add(pos) as *const [u8; 4])) as usize;
            pos += 4;
            let byte_len = (char_len + 1).saturating_mul(2);
            if pos + byte_len > total_len {
                continue;
            }
            let wide_slice = std::slice::from_raw_parts(base.add(pos) as *const u16, char_len);
            let path = String::from_utf16_lossy(wide_slice);
            pos += byte_len;

            // Bit 0x40: EVERYTHING_IPC_QUERY2_REQUEST_DATE_MODIFIED -> FILETIME (u64)
            let mut mtime_secs = 0i64;
            if (list.request_flags & EVERYTHING_IPC_QUERY2_REQUEST_DATE_MODIFIED) != 0
                && pos + 8 <= total_len
            {
                let ft = u64::from_le_bytes(*(base.add(pos) as *const [u8; 8]));
                if let Some(secs) = filetime_to_unix_secs(ft) {
                    mtime_secs = secs;
                }
            }

            results.push(IndexedChartFile { path, mtime_secs });
        }
        results
    }

    pub fn query_everything(search: &str) -> Result<Vec<IndexedChartFile>, String> {
        let (target_hwnd, _) =
            find_everything_hwnd().ok_or_else(|| "Everything IPC window not found".to_string())?;

        IPC_RESULT.with(|cell| {
            *cell.borrow_mut() = None;
        });

        let class_name = to_wide("RAJA_EVERYTHING_IPC_RECEIVER");
        let hinst = unsafe { GetModuleHandleW(null()) };

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let receiver_hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                hinst,
                null(),
            )
        };
        if receiver_hwnd.is_null() {
            return Err("Failed to create Win32 IPC receiver window".to_string());
        }

        let wide_search = to_wide(search);
        let header_size = std::mem::size_of::<EverythingIpcQuery2>();
        let payload_size = header_size + wide_search.len() * 2;
        let mut buf = vec![0u8; payload_size];

        let query = EverythingIpcQuery2 {
            reply_hwnd: receiver_hwnd as usize as u32,
            reply_copydata_message: REPLY_COPYDATA_MSG,
            search_flags: 0,
            offset: 0,
            max_results: 0xFFFF_FFFF, // ALL matching BMS files
            request_flags: EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME
                | EVERYTHING_IPC_QUERY2_REQUEST_DATE_MODIFIED,
            sort_type: EVERYTHING_IPC_SORT_PATH_ASCENDING,
        };

        unsafe {
            std::ptr::copy_nonoverlapping(
                &query as *const _ as *const u8,
                buf.as_mut_ptr(),
                header_size,
            );
            std::ptr::copy_nonoverlapping(
                wide_search.as_ptr() as *const u8,
                buf.as_mut_ptr().add(header_size),
                wide_search.len() * 2,
            );
        }

        let cds = COPYDATASTRUCT {
            dwData: EVERYTHING_IPC_COPYDATA_QUERY2W,
            cbData: payload_size as u32,
            lpData: buf.as_mut_ptr() as *mut _,
        };

        let sent = unsafe {
            SendMessageW(
                target_hwnd,
                WM_COPYDATA,
                receiver_hwnd as WPARAM,
                &cds as *const _ as LPARAM,
            )
        };

        if sent == 0 {
            unsafe {
                DestroyWindow(receiver_hwnd);
            }
            return Err("Everything IPC rejected query (WM_COPYDATA returned 0)".to_string());
        }

        // Pump messages until Everything sends the reply WM_COPYDATA
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        unsafe {
            while GetMessageW(&mut msg, receiver_hwnd, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            DestroyWindow(receiver_hwnd);
        }

        IPC_RESULT.with(|cell| {
            cell.borrow_mut()
                .take()
                .ok_or_else(|| "No reply received from Everything IPC".to_string())
        })
    }
}
