use crate::config::{parse_tolerant_json, write_json_atomic};
use crate::models::{
    SkinDetailPayload, SkinFileChoice, SkinListItem, SkinPropertyValues, SkinSlotConfig,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use flate2::{write::ZlibEncoder, Compression};
use serde_json::{Map, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use walkdir::WalkDir;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Scans `skin/` inside `game_dir` for all `.luaskin`, `.json`, and `.lr2skin` files and loads their headers.
pub fn scan_all_skins(
    java_exe: &str,
    game_dir: &Path,
    core_jar_rel: &str,
    skin_dir_rel: &str,
) -> Result<Vec<SkinListItem>, String> {
    let skin_root = if Path::new(skin_dir_rel).is_absolute() {
        PathBuf::from(skin_dir_rel)
    } else {
        game_dir.join(skin_dir_rel)
    };
    if !skin_root.is_dir() {
        return Ok(Vec::new());
    }

    let mut candidates = Vec::new();
    for entry in WalkDir::new(&skin_root)
        .max_depth(5)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let ext_low = ext.to_ascii_lowercase();
        let is_skin = match ext_low.as_str() {
            "luaskin" | "lr2skin" => true,
            "json" => {
                // Quick heuristic filter so we don't try to parse huge non-skin JSON assets
                if let Ok(meta) = fs::metadata(p) {
                    if meta.len() < 40 || meta.len() > 4_000_000 {
                        false
                    } else if let Ok(head) = fs::read(p) {
                        let snippet = String::from_utf8_lossy(&head[..head.len().min(600)]);
                        snippet.contains("\"type\"") && snippet.contains("\"name\"")
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        if is_skin {
            let rel = p
                .strip_prefix(game_dir)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            candidates.push(rel);
        }
    }

    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    candidates.sort();

    let helpers_jar = crate::java_helpers::ensure_helpers_jar()?;
    let tmp_dir = std::env::temp_dir().join("raja_launcher_probe");
    let list_file = tmp_dir.join("skin_candidates.txt");
    let out_file = tmp_dir.join("skin_list_out.json");
    let _ = fs::remove_file(&out_file);
    fs::write(&list_file, candidates.join("\n"))
        .map_err(|e| format!("Failed to write candidate list: {}", e))?;

    let core_full = game_dir.join(core_jar_rel);
    let cp = format!(
        "{};{}",
        core_full.to_string_lossy(),
        helpers_jar.to_string_lossy()
    );
    let mut cmd = Command::new(java_exe);
    cmd.current_dir(game_dir)
        .arg("-Dfile.encoding=UTF-8")
        .arg("-cp")
        .arg(&cp)
        .arg("SkinInspector")
        .arg("list")
        .arg(&list_file)
        .arg(&out_file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to invoke SkinInspector list: {}", e))?;

    if out_file.is_file() {
        let json_str = fs::read_to_string(&out_file)
            .map_err(|e| format!("Failed to read skin list output: {}", e))?;
        let mut items: Vec<SkinListItem> = serde_json::from_str(&json_str)
            .map_err(|e| format!("Failed to parse SkinInspector list JSON: {}", e))?;
        items.sort_by(|a, b| {
            a.skin_type_id
                .cmp(&b.skin_type_id)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        return Ok(items);
    }

    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "SkinInspector list returned no output: {}",
        stderr.chars().take(400).collect::<String>()
    ))
}

/// Normalizes LR2 / Windows skin paths: converts `\` -> `/`, strips leading `./`,
/// and maps beatoraja's virtual `LR2files/Theme` alias to `skin`.
pub fn normalize_lr2_path(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    let low = s.to_ascii_lowercase();
    if low.starts_with("lr2files/theme/") {
        return format!("skin/{}", &s[15..]);
    }
    if low == "lr2files/theme" {
        return "skin".to_string();
    }
    s
}

/// Resolves a beatoraja `CustomFile.path` wildcard pattern (e.g. `skin/ModernChic/Play/parts/common/bomb/*.png`
/// or `.\LR2files\Theme\Askin\Play\bomb\*.png` or `skin/.../bomb/*|png|jpg`) into concrete choices.
pub fn resolve_custom_file_choices(
    game_dir: &Path,
    skin_parent: Option<&Path>,
    pattern: &str,
) -> Vec<SkinFileChoice> {
    let norm = normalize_lr2_path(pattern);
    if norm.is_empty() {
        return Vec::new();
    }

    // Try resolving relative to skin's parent directory first if pattern doesn't start with `skin/`
    if let Some(sp) = skin_parent {
        if !norm.to_ascii_lowercase().starts_with("skin/") {
            let from_parent = resolve_choices_from_base(sp, &norm);
            if !from_parent.is_empty() {
                return from_parent;
            }
        }
    }
    let from_game = resolve_choices_from_base(game_dir, &norm);
    if !from_game.is_empty() {
        return from_game;
    }
    if let Some(sp) = skin_parent {
        return resolve_choices_from_base(sp, &norm);
    }
    Vec::new()
}

fn resolve_choices_from_base(base_dir: &Path, norm: &str) -> Vec<SkinFileChoice> {
    // Handle optional extension list after `|` (beatoraja supports `path/*|png|jpg` in some skins)
    let (path_part, allowed_exts): (&str, Vec<String>) = if let Some((left, right)) = norm.split_once('|') {
        let exts = right
            .split('|')
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        (left, exts)
    } else {
        (norm, Vec::new())
    };

    // Split on the wildcard segment (`*`)
    let Some(star_pos) = path_part.find('*') else {
        let full = base_dir.join(path_part);
        if full.exists() {
            let fname = full
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path_part.to_string());
            return vec![SkinFileChoice {
                file_name: fname,
                abs_path: full.to_string_lossy().to_string(),
                is_dir: full.is_dir(),
            }];
        }
        return Vec::new();
    };

    let before_star = &path_part[..star_pos];
    let after_star = &path_part[star_pos + 1..];

    let (dir_rel, prefix) = match before_star.rfind('/') {
        Some(idx) => (&before_star[..idx], &before_star[idx + 1..]),
        None => ("", before_star),
    };

    // Check if there's a nested path after `*` (e.g. `notes/*/notes.png`)
    let (suffix, inner_rel) = match after_star.find('/') {
        Some(idx) => (&after_star[..idx], Some(&after_star[idx + 1..])),
        None => (after_star, None),
    };

    let search_dir = if dir_rel.is_empty() {
        base_dir.to_path_buf()
    } else {
        base_dir.join(dir_rel)
    };

    let Ok(rd) = fs::read_dir(&search_dir) else {
        return Vec::new();
    };

    let prefix_low = prefix.to_ascii_lowercase();
    let suffix_low = suffix.to_ascii_lowercase();
    let suffix_is_image_ext = matches!(
        suffix_low.as_str(),
        ".png" | ".bmp" | ".tga" | ".jpg" | ".jpeg" | ".gif" | ".webp"
    );
    let mut choices = Vec::new();

    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let name_low = name.to_ascii_lowercase();
        let suffix_ok = if suffix_low.is_empty() {
            true
        } else if name_low.ends_with(&suffix_low) {
            true
        } else if suffix_is_image_ext && p.is_file() {
            // Beatoraja accepts .png / .bmp / .tga / .jpg interchangeably in LR2 #CUSTOMFILE image slots
            is_supported_image_path(&p)
        } else {
            false
        };
        if !name_low.starts_with(&prefix_low) || !suffix_ok {
            continue;
        }
        if !allowed_exts.is_empty() && p.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if !allowed_exts.contains(&ext) {
                continue;
            }
        }

        if let Some(inner) = inner_rel {
            let nested = p.join(inner);
            if nested.exists() {
                choices.push(SkinFileChoice {
                    file_name: name,
                    abs_path: nested.to_string_lossy().to_string(),
                    is_dir: nested.is_dir(),
                });
            }
        } else {
            choices.push(SkinFileChoice {
                file_name: name,
                abs_path: p.to_string_lossy().to_string(),
                is_dir: p.is_dir(),
            });
        }
    }

    choices.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    choices
}

/// Inspects a single skin in detail (header + custom files/options/offsets + evaluated headless preview AST).
pub fn inspect_skin_detail(
    java_exe: &str,
    game_dir: &Path,
    core_jar_rel: &str,
    skin_rel_path: &str,
    properties: Option<&SkinPropertyValues>,
) -> Result<SkinDetailPayload, String> {
    let helpers_jar = crate::java_helpers::ensure_helpers_jar()?;
    let tmp_dir = std::env::temp_dir().join("raja_launcher_probe");
    let prop_file = tmp_dir.join("skin_props.json");
    let out_file = tmp_dir.join("skin_inspect_out.json");
    let _ = fs::remove_file(&out_file);

    if let Some(props) = properties {
        let json = serde_json::to_string(props)
            .map_err(|e| format!("Failed to serialize skin properties: {}", e))?;
        fs::write(&prop_file, json).map_err(|e| format!("Failed to write skin props: {}", e))?;
    } else {
        fs::write(&prop_file, "{}").map_err(|e| format!("Failed to write empty props: {}", e))?;
    }

    let core_full = game_dir.join(core_jar_rel);
    let cp = format!(
        "{};{}",
        core_full.to_string_lossy(),
        helpers_jar.to_string_lossy()
    );
    let mut cmd = Command::new(java_exe);
    cmd.current_dir(game_dir)
        .arg("-Dfile.encoding=UTF-8")
        .arg("-cp")
        .arg(&cp)
        .arg("SkinInspector")
        .arg("inspect")
        .arg(skin_rel_path)
        .arg(&prop_file)
        .arg(&out_file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run SkinInspector inspect: {}", e))?;

    if out_file.is_file() {
        let json_str = fs::read_to_string(&out_file)
            .map_err(|e| format!("Failed to read skin detail output: {}", e))?;
        let mut detail: SkinDetailPayload = serde_json::from_str(&json_str)
            .map_err(|e| format!("Failed to parse SkinDetailPayload JSON: {}", e))?;

        let skin_full = game_dir.join(skin_rel_path);
        let skin_parent = skin_full.parent();
        for cf in &mut detail.files {
            cf.choices = resolve_custom_file_choices(game_dir, skin_parent, &cf.pattern);
        }
        return Ok(detail);
    }

    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "SkinInspector inspect failed for {}: {}",
        skin_rel_path,
        stderr.chars().take(500).collect::<String>()
    ))
}

fn is_supported_image_path(p: &Path) -> bool {
    let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "tga"
    )
}

/// Resolves an image path, falling back to sibling image extensions (e.g. `.bmp` -> `.png` / `.tga`)
/// just like beatoraja's `SkinLoader.getTexture`.
fn resolve_existing_image_candidate(path: &Path) -> Option<PathBuf> {
    if path.exists() {
        return Some(path.to_path_buf());
    }
    let parent = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    for ext in ["png", "bmp", "tga", "jpg", "jpeg", "webp", "gif"] {
        let alt = parent.join(format!("{}.{}", stem, ext));
        if alt.is_file() {
            return Some(alt);
        }
    }
    None
}

/// Resolves an image asset (file or folder containing an image) to a Base64 Data URL for HTML5 Canvas preview.
/// Automatically transcodes `.tga` (common in classic LR2 skins) to PNG RGBA in memory.
pub fn read_skin_asset_data_url(game_dir: &Path, asset_path: &str) -> Result<String, String> {
    let raw_p = PathBuf::from(asset_path);
    let mut full = if raw_p.is_absolute() {
        raw_p
    } else {
        game_dir.join(normalize_lr2_path(asset_path))
    };

    if !full.exists() {
        if let Some(alt) = resolve_existing_image_candidate(&full) {
            full = alt;
        }
    }

    // If a CustomFile choice is a directory, pick the first image file inside it
    if full.is_dir() {
        let mut found = None;
        if let Ok(rd) = fs::read_dir(&full) {
            let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            files.sort();
            for p in files {
                if p.is_file() && is_supported_image_path(&p) {
                    found = Some(p);
                    break;
                }
            }
        }
        if let Some(img) = found {
            full = img;
        } else {
            return Err("No image file found inside selected directory".to_string());
        }
    }

    if !full.is_file() {
        return Err(format!("Asset file not found: {}", full.display()));
    }

    let ext = full
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let bytes = fs::read(&full)
        .map_err(|e| format!("Failed to read asset {}: {}", full.display(), e))?;

    if ext == "tga" {
        let png_bytes = decode_tga_to_png(&bytes)
            .map_err(|e| format!("Failed to decode TGA {}: {}", full.display(), e))?;
        return Ok(format!("data:image/png;base64,{}", BASE64.encode(&png_bytes)));
    }

    let mime = mime_for_image(&full)
        .ok_or_else(|| format!("Unsupported image format: {}", full.display()))?;
    Ok(format!("data:{};base64,{}", mime, BASE64.encode(&bytes)))
}

fn mime_for_image(p: &Path) -> Option<&'static str> {
    let ext = p.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "bmp" => Some("image/bmp"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Decodes an uncompressed or RLE-compressed Truecolor / Grayscale TGA into a standard RGBA PNG.
fn decode_tga_to_png(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 18 {
        return Err("TGA header too short".to_string());
    }
    let id_len = data[0] as usize;
    let color_map_type = data[1];
    let image_type = data[2];
    let cm_length = u16::from_le_bytes([data[5], data[6]]) as usize;
    let cm_entry_size = data[7] as usize;
    let width = u16::from_le_bytes([data[12], data[13]]) as usize;
    let height = u16::from_le_bytes([data[14], data[15]]) as usize;
    let bpp = data[16] as usize;
    let descriptor = data[17];
    let top_origin = (descriptor & 0x20) != 0;

    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return Err(format!("Invalid TGA dimensions {}x{}", width, height));
    }
    if color_map_type != 0 && image_type != 1 && image_type != 9 {
        // Skip colormap if present on non-indexed
    }
    let bytes_per_pixel = match bpp {
        8 => 1,
        15 | 16 => 2,
        24 => 3,
        32 => 4,
        _ => return Err(format!("Unsupported TGA bit depth: {}", bpp)),
    };
    let cm_bytes = if color_map_type == 1 {
        cm_length * ((cm_entry_size + 7) / 8)
    } else {
        0
    };
    let mut pos = 18 + id_len + cm_bytes;
    if pos > data.len() {
        return Err("TGA pixel data out of bounds".to_string());
    }

    let pixel_count = width * height;
    let mut rgba = vec![0u8; pixel_count * 4];

    let read_pixel = |slice: &[u8]| -> [u8; 4] {
        match bytes_per_pixel {
            1 => {
                let v = slice[0];
                [v, v, v, 255]
            }
            2 => {
                let v = u16::from_le_bytes([slice[0], slice[1]]);
                let r = (((v >> 10) & 0x1F) * 255 / 31) as u8;
                let g = (((v >> 5) & 0x1F) * 255 / 31) as u8;
                let b = ((v & 0x1F) * 255 / 31) as u8;
                [r, g, b, 255]
            }
            3 => [slice[2], slice[1], slice[0], 255],
            4 => [slice[2], slice[1], slice[0], slice[3]],
            _ => [0, 0, 0, 255],
        }
    };

    let put_pixel = |buf: &mut [u8], idx: usize, px: [u8; 4]| {
        let row = idx / width;
        let col = idx % width;
        let dst_row = if top_origin { row } else { height - 1 - row };
        let off = (dst_row * width + col) * 4;
        buf[off..off + 4].copy_from_slice(&px);
    };

    match image_type {
        2 | 3 => {
            // Uncompressed true-color or grayscale
            for i in 0..pixel_count {
                if pos + bytes_per_pixel > data.len() {
                    break;
                }
                let px = read_pixel(&data[pos..pos + bytes_per_pixel]);
                pos += bytes_per_pixel;
                put_pixel(&mut rgba, i, px);
            }
        }
        10 | 11 => {
            // RLE true-color or grayscale
            let mut i = 0usize;
            while i < pixel_count && pos < data.len() {
                let header = data[pos];
                pos += 1;
                let count = ((header & 0x7F) as usize) + 1;
                if (header & 0x80) != 0 {
                    if pos + bytes_per_pixel > data.len() {
                        break;
                    }
                    let px = read_pixel(&data[pos..pos + bytes_per_pixel]);
                    pos += bytes_per_pixel;
                    for _ in 0..count {
                        if i >= pixel_count {
                            break;
                        }
                        put_pixel(&mut rgba, i, px);
                        i += 1;
                    }
                } else {
                    for _ in 0..count {
                        if i >= pixel_count || pos + bytes_per_pixel > data.len() {
                            break;
                        }
                        let px = read_pixel(&data[pos..pos + bytes_per_pixel]);
                        pos += bytes_per_pixel;
                        put_pixel(&mut rgba, i, px);
                        i += 1;
                    }
                }
            }
        }
        _ => return Err(format!("Unsupported TGA image type: {}", image_type)),
    }

    // Some legacy 32-bit LR2 TGAs write 0 in the alpha channel for every pixel (RGBX opaque)
    if bytes_per_pixel == 4 && rgba.chunks_exact(4).all(|px| px[3] == 0) {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    encode_rgba_png(width as u32, height as u32, &rgba)
}

fn png_crc32(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = png_crc32(chunk_type, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    let row_bytes = width as usize * 4;
    for y in 0..height as usize {
        raw.push(0u8); // filter type 0 (None)
        raw.extend_from_slice(&rgba[y * row_bytes..(y + 1) * row_bytes]);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw).map_err(|e| e.to_string())?;
    let compressed = enc.finish().map_err(|e| e.to_string())?;

    let mut out = Vec::with_capacity(compressed.len() + 64);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &compressed);
    push_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

/// Resolves a `source.pattern` when the user overrides a specific `CustomFile.pattern` with a new filename,
/// so swapping a bomb/note/judge texture updates the preview immediately without waiting for Lua/LR2 re-eval!
pub fn resolve_overridden_source_path(
    game_dir: &Path,
    skin_rel_path: &str,
    source_pattern: &str,
    custom_file_pattern: &str,
    selected_file_name: &str,
) -> Option<String> {
    if selected_file_name.is_empty() || selected_file_name.eq_ignore_ascii_case("Random") {
        return None;
    }
    let skin_full = game_dir.join(skin_rel_path);
    let bases: Vec<&Path> = match skin_full.parent() {
        Some(p) => vec![p, game_dir],
        None => vec![game_dir],
    };
    let sp = normalize_lr2_path(source_pattern);
    let cfp_raw = normalize_lr2_path(
        custom_file_pattern
            .split('|')
            .next()
            .unwrap_or(custom_file_pattern),
    );

    // `CustomFile.path` in beatoraja often includes the skin's parent dir prefix (e.g. `skin/ModernChic/Play/...`)
    // whereas `JsonSkin.Source.path` is relative to the skin parent dir (e.g. `Play/...`).
    let skin_parent_rel = Path::new(skin_rel_path)
        .parent()
        .map(|p| normalize_lr2_path(&p.to_string_lossy()))
        .unwrap_or_default();
    let mut cfp_variants = vec![cfp_raw.clone()];
    if !skin_parent_rel.is_empty() {
        let prefix = format!("{}/", skin_parent_rel.trim_end_matches('/'));
        if cfp_raw.to_lowercase().starts_with(&prefix.to_lowercase()) {
            cfp_variants.push(cfp_raw[prefix.len()..].to_string());
        }
    }

    for base in bases {
        for cfp in &cfp_variants {
            // Case 1: Same wildcard directory (exact pattern OR same dir + `*.<ext>`)
            if let (Some(sp_star), Some(cf_star)) = (sp.find('*'), cfp.find('*')) {
                let sp_dir = sp[..sp_star]
                    .rfind('/')
                    .map(|i| &sp[..=i])
                    .unwrap_or("");
                let cf_dir = cfp[..cf_star]
                    .rfind('/')
                    .map(|i| &cfp[..=i])
                    .unwrap_or("");
                if sp_dir.eq_ignore_ascii_case(cf_dir) && !sp[sp_star + 1..].contains('/') {
                    let candidate = base.join(format!("{}{}", sp_dir, selected_file_name));
                    if let Some(found) = resolve_existing_image_candidate(&candidate) {
                        return Some(found.to_string_lossy().to_string());
                    }
                }
            }

            // Case 2: Folder wildcard prefix (e.g. CustomFile `Play/parts/common/notes/*` -> Source `Play/parts/common/notes/*/notes.png`)
            if let Some(cf_star) = cfp.find('*') {
                let cf_prefix = &cfp[..cf_star];
                if sp.to_lowercase().starts_with(&cf_prefix.to_lowercase()) {
                    let rest = &sp[cf_prefix.len()..];
                    if let Some(rest_star) = rest.find('*') {
                        let replaced = format!(
                            "{}{}{}{}",
                            cf_prefix,
                            &rest[..rest_star],
                            selected_file_name,
                            &rest[rest_star + 1..]
                        );
                        let candidate = base.join(&replaced);
                        if let Some(found) = resolve_existing_image_candidate(&candidate) {
                            return Some(found.to_string_lossy().to_string());
                        }
                    }
                }
            }
        }
    }

    None
}

/// Reads all configured skin slots from `player/<player_id>/config_player.json`.
pub fn read_player_skins(game_dir: &Path, player_id: &str) -> Result<Vec<SkinSlotConfig>, String> {
    let path = game_dir
        .join("player")
        .join(player_id)
        .join("config_player.json");
    let raw = parse_tolerant_json(&path)?;

    let mut slots = Vec::new();
    if let Some(arr) = raw.get("skin").and_then(|v| v.as_array()) {
        for (idx, item) in arr.iter().enumerate() {
            if item.is_null() {
                continue;
            }
            let skin_path = item
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .replace('\\', "/");
            if skin_path.is_empty() {
                continue;
            }
            let props = item
                .get("properties")
                .and_then(|v| serde_json::from_value::<SkinPropertyValues>(v.clone()).ok())
                .unwrap_or(SkinPropertyValues {
                    option: Vec::new(),
                    file: Vec::new(),
                    offset: Vec::new(),
                });
            slots.push(SkinSlotConfig {
                slot_index: idx,
                path: skin_path,
                properties: props,
            });
        }
    }
    Ok(slots)
}

/// Saves a single skin slot (and updates `skinHistory`) non-destructively into `config_player.json`.
pub fn save_player_skin_slot(
    game_dir: &Path,
    player_id: &str,
    slot_config: SkinSlotConfig,
) -> Result<Vec<SkinSlotConfig>, String> {
    let path = game_dir
        .join("player")
        .join(player_id)
        .join("config_player.json");
    let mut raw = parse_tolerant_json(&path)?;
    let Some(root) = raw.as_object_mut() else {
        return Err("Invalid config_player.json root".to_string());
    };

    let skin_entry_val = serde_json::json!({
        "path": slot_config.path,
        "properties": {
            "option": slot_config.properties.option,
            "file": slot_config.properties.file,
            "offset": slot_config.properties.offset,
        }
    });

    // Ensure `skin` array is large enough for slot_index
    let arr = root
        .entry("skin".to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(vec) = arr.as_array_mut() {
        while vec.len() <= slot_config.slot_index {
            vec.push(Value::Null);
        }
        vec[slot_config.slot_index] = skin_entry_val.clone();
    }

    // Update or append in `skinHistory` so switching skins preserves custom settings
    let hist = root
        .entry("skinHistory".to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(hvec) = hist.as_array_mut() {
        let norm_target = slot_config.path.replace('\\', "/").to_lowercase();
        if let Some(existing) = hvec.iter_mut().find(|v| {
            v.get("path")
                .and_then(|p| p.as_str())
                .map(|s| s.replace('\\', "/").to_lowercase() == norm_target)
                .unwrap_or(false)
        }) {
            *existing = skin_entry_val;
        } else {
            hvec.push(skin_entry_val);
        }
    }

    write_json_atomic(&path, &raw)?;
    read_player_skins(game_dir, player_id)
}

/// Looks up previously saved `SkinPropertyValues` for a skin path from `skinHistory` (if any).
pub fn lookup_skin_history(
    game_dir: &Path,
    player_id: &str,
    skin_path: &str,
) -> Result<Option<SkinPropertyValues>, String> {
    let path = game_dir
        .join("player")
        .join(player_id)
        .join("config_player.json");
    let raw = parse_tolerant_json(&path)?;
    let norm = skin_path.replace('\\', "/").to_lowercase();

    if let Some(hvec) = raw.get("skinHistory").and_then(|v| v.as_array()) {
        for item in hvec {
            if let Some(p) = item.get("path").and_then(|v| v.as_str()) {
                if p.replace('\\', "/").to_lowercase() == norm {
                    if let Some(props) = item.get("properties") {
                        if let Ok(parsed) =
                            serde_json::from_value::<SkinPropertyValues>(props.clone())
                        {
                            return Ok(Some(parsed));
                        }
                    }
                }
            }
        }
    }
    let _ = Map::new(); // keep import used if needed
    Ok(None)
}
