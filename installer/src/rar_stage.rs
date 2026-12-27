//! One-step MHOL client archive extractor (`.rar` / `.7z` / `.zip` -> `.mhol-ifs-cache/`).
//! Allows users to point directly at `MHO_FullDirectory_Final.rar` (or its folder `E:\MHOL`)
//! and extracts ONLY `*.ifs` packages using the fastest local backend:
//!   1. 7-Zip (`7z.exe`) — multi-threaded, fastest RAR5
//!   2. WinRAR (`UnRAR.exe`)
//!   3. Windows 10/11 built-in `C:\Windows\System32\tar.exe` (zero third-party software needed!)
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct RarCacheMeta {
    archive_name: String,
    archive_size: u64,
    ifs_count: usize,
}

#[derive(Debug, Clone)]
pub struct StagedRarResult {
    pub effective_client_dir: PathBuf,
    pub cache_dir_created: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
enum Backend {
    SevenZip,
    UnRar,
    WindowsTar,
}

fn find_extractor() -> Option<(Backend, PathBuf)> {
    // 1. Prefer 7-Zip (fastest multi-threaded RAR5 extractor)
    let seven_z_candidates = [
        PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"),
        PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe"),
        PathBuf::from("7z.exe"),
        PathBuf::from("7z"),
    ];
    for c in &seven_z_candidates {
        if c.is_absolute() && c.is_file() {
            return Some((Backend::SevenZip, c.clone()));
        }
        if !c.is_absolute()
            && Command::new(c)
                .arg("--help")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok()
        {
            return Some((Backend::SevenZip, c.clone()));
        }
    }

    // 2. WinRAR UnRAR
    let unrar_candidates = [
        PathBuf::from(r"C:\Program Files\WinRAR\UnRAR.exe"),
        PathBuf::from(r"C:\Program Files (x86)\WinRAR\UnRAR.exe"),
        PathBuf::from("UnRAR.exe"),
    ];
    for c in &unrar_candidates {
        if c.is_absolute() && c.is_file() {
            return Some((Backend::UnRar, c.clone()));
        }
    }

    // 3. Windows 10/11 built-in bsdtar (supports RAR5 natively!)
    let sys_tar = PathBuf::from(r"C:\Windows\System32\tar.exe");
    if sys_tar.is_file() {
        return Some((Backend::WindowsTar, sys_tar));
    }
    if Command::new("tar")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
    {
        return Some((Backend::WindowsTar, PathBuf::from("tar")));
    }
    None
}

fn has_ready_client_data(dir: &Path, depth: usize) -> bool {
    if depth > 6 {
        return false;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_file() {
            let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if (name.starts_with("base_") && name.ends_with(".ifs"))
                || name == "em013a.chr"
                || name == "em049.chr"
                || name == "em010_u02.chr"
            {
                return true;
            }
        } else if ft.is_dir() {
            let dname = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if dname == ".mhol-ifs-cache" {
                continue;
            }
            if has_ready_client_data(&p, depth + 1) {
                return true;
            }
        }
    }
    false
}

fn find_large_archive(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(u64, PathBuf)> = None;
    let Ok(rd) = fs::read_dir(dir) else {
        return None;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "rar" | "7z" | "zip") {
            let len = ent.metadata().map(|m| m.len()).unwrap_or(0);
            if len > 500_000_000 && best.as_ref().is_none_or(|(bl, _)| len > *bl) {
                best = Some((len, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn count_ifs_files(dir: &Path) -> usize {
    let mut total = 0usize;
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            total += count_ifs_files(&p);
        } else if p
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ifs"))
        {
            total += 1;
        }
    }
    total
}

/// If `input` is a `.rar`/`.7z`/`.zip` archive (or a folder containing `MHO_FullDirectory_Final.rar`
/// without `base_*.ifs` already extracted), automatically extract ONLY `*.ifs` into
/// `<parent>/.mhol-ifs-cache/` and return the directory ready for `ClientIndex::open`.
pub fn prepare_client_source(
    input: &Path,
    zh: bool,
    log: &mut dyn FnMut(String),
) -> Result<StagedRarResult, String> {
    if !input.exists() {
        return Err(format!("MHOL client path does not exist: {}", input.display()));
    }

    let archive_path = if input.is_file() {
        let ext = input
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "rar" | "7z" | "zip") {
            Some(input.to_path_buf())
        } else {
            return Err(format!(
                "Expected a folder or .rar/.7z/.zip MHOL archive, got: {}",
                input.display()
            ));
        }
    } else if has_ready_client_data(input, 0) {
        return Ok(StagedRarResult {
            effective_client_dir: input.to_path_buf(),
            cache_dir_created: None,
        });
    } else {
        find_large_archive(input)
    };

    let Some(archive) = archive_path else {
        return Ok(StagedRarResult {
            effective_client_dir: input.to_path_buf(),
            cache_dir_created: None,
        });
    };

    let parent_dir = archive
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let cache_dir = parent_dir.join(".mhol-ifs-cache");
    let meta_path = cache_dir.join(".rar-cache.json");
    let archive_name = archive
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let archive_size = fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);

    // Instant reuse if already extracted from the exact same archive
    if let Ok(raw) = fs::read_to_string(&meta_path) {
        if let Ok(prev) = serde_json::from_str::<RarCacheMeta>(&raw) {
            if prev.archive_name == archive_name
                && prev.archive_size == archive_size
                && prev.ifs_count > 0
                && count_ifs_files(&cache_dir) >= prev.ifs_count
            {
                log(if zh {
                    format!(
                        "      [一步到位缓存命中] 直接复用已从 {} 提取的 {} 个 .ifs ({})",
                        archive_name,
                        prev.ifs_count,
                        cache_dir.display()
                    )
                } else {
                    format!(
                        "      [One-Step RAR Cache Hit] Reusing {} .ifs extracted from {} ({})",
                        prev.ifs_count,
                        archive_name,
                        cache_dir.display()
                    )
                });
                return Ok(StagedRarResult {
                    effective_client_dir: parent_dir,
                    cache_dir_created: Some(cache_dir),
                });
            }
        }
    }

    let Some((backend, exe)) = find_extractor() else {
        return Err(if zh {
            format!(
                "检测到 {}，但系统未找到 7-Zip / WinRAR / Windows tar.exe，请安装 7-Zip 或手动解压该压缩包。",
                archive_name
            )
        } else {
            format!(
                "Detected {}, but no 7z / UnRAR / Windows tar.exe found. Install 7-Zip or extract the archive manually.",
                archive_name
            )
        });
    };

    fs::create_dir_all(&cache_dir).map_err(|e| format!("mkdir {}: {e}", cache_dir.display()))?;
    log(if zh {
        format!(
            "      [压缩包一步到位] 正在使用 {} 从 {} 提取 *.ifs 到 {}（仅提取 .ifs，首次约需 1-3 分钟，请稍候）...",
            exe.display(),
            archive_name,
            cache_dir.display()
        )
    } else {
        format!(
            "      [One-Step Archive Mode] Extracting *.ifs from {} via {} into {} (first run takes ~1-3 min, please wait)...",
            archive_name,
            exe.display(),
            cache_dir.display()
        )
    });

    let mut cmd = Command::new(&exe);
    match backend {
        Backend::SevenZip => {
            cmd.arg("e")
                .arg("-y")
                .arg(format!("-o{}", cache_dir.display()))
                .arg(&archive)
                .arg("*.ifs")
                .arg("-r");
        }
        Backend::UnRar => {
            cmd.arg("e")
                .arg("-o+")
                .arg("-idq")
                .arg(&archive)
                .arg("*.ifs")
                .arg(format!("{}\\", cache_dir.display()));
        }
        Backend::WindowsTar => {
            cmd.arg("-xf")
                .arg(&archive)
                .arg("-C")
                .arg(&cache_dir)
                .arg("*.ifs");
        }
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed to launch {}: {e}", exe.display()))?;

    let ifs_count = count_ifs_files(&cache_dir);
    if !output.status.success() && ifs_count == 0 {
        let err_tail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Archive extraction failed ({:?}, exit={}): {}",
            backend,
            output.status,
            err_tail.trim()
        ));
    }

    let meta = RarCacheMeta {
        archive_name: archive_name.clone(),
        archive_size,
        ifs_count,
    };
    let _ = fs::write(
        &meta_path,
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    );
    log(if zh {
        format!("      [完成] 已从 {} 提取 {ifs_count} 个 .ifs 文件，正在建立零解包索引...", archive_name)
    } else {
        format!("      [Done] Extracted {ifs_count} .ifs archive(s) from {archive_name}; indexing directly...")
    });

    Ok(StagedRarResult {
        effective_client_dir: parent_dir,
        cache_dir_created: Some(cache_dir),
    })
}
