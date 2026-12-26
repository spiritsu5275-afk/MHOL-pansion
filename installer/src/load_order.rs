//! Safe load_order.txt manager: guarantees 0-mhgu-sdk -> mhol-core -> mhol-maps -> mhol-*
//! while preserving every other user mod (DE, Frontier, MH4G, MHXR, utilities, etc.).
use std::fs;
use std::path::Path;

const MANAGED_ORDER: &[&str] = &[
    "0-mhgu-sdk",
    "mhol-core",
    "mhol-maps",
    "mhol-estrellian",
    "mhol-beetles",
    "mhol-aoi-hermitaur",
];

pub fn update_load_order(
    mods_dir: &Path,
    installed_modules: &[String],
    ensure_sdk_first: bool,
) -> Result<Vec<String>, String> {
    let path = mods_dir.join("load_order.txt");
    let existing = if path.is_file() {
        fs::read_to_string(&path).map_err(|e| format!("read load_order.txt: {e}"))?
    } else {
        String::new()
    };

    let mut preserved = Vec::new();
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let is_managed = MANAGED_ORDER
            .iter()
            .any(|m| m.eq_ignore_ascii_case(trimmed));
        if !is_managed {
            preserved.push(trimmed.to_string());
        }
    }

    let mut final_list = Vec::new();
    if ensure_sdk_first
        || mods_dir
            .join("0-mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro")
            .is_file()
    {
        final_list.push("0-mhgu-sdk".to_string());
    }

    // Keep user's existing mods (Forge, Frontier, MH4G, utilities, etc.) right after SDK
    for item in preserved {
        if !final_list.iter().any(|x| x.eq_ignore_ascii_case(&item)) {
            final_list.push(item);
        }
    }

    // Append MHOL-pansion modules in strict dependency order
    for &m in &MANAGED_ORDER[1..] {
        if installed_modules.iter().any(|x| x.eq_ignore_ascii_case(m)) {
            final_list.push(m.to_string());
        }
    }

    let mut content = String::from("# Managed by MHOL-pansion Installer v1.2 (safe coexistence order)\n");
    for entry in &final_list {
        content.push_str(entry);
        content.push('\n');
    }
    fs::create_dir_all(mods_dir).map_err(|e| e.to_string())?;
    fs::write(&path, content).map_err(|e| format!("write load_order.txt: {e}"))?;
    Ok(final_list)
}
