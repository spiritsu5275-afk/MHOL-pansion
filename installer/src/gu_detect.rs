//! MHGU target platform detection (MHGURecomp / Ryujinx / Eden / Switch SD)
//! plus MHGU-Definitive-Edition & 0-mhgu-sdk coexistence checks.
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Platform {
    MhguRecomp,
    EmulatorModsDir,
    SwitchAtmosphere,
    CustomModsDir,
}

#[derive(Debug, Clone)]
pub struct GuTarget {
    pub mods_dir: PathBuf,
    pub romfs_dir: Option<PathBuf>,
    pub platform: Platform,
    pub has_forge: bool,
    pub has_sdk: bool,
    pub has_mhgu_de: bool,
    pub legacy_ol_mods: Vec<String>,
}

pub fn inspect_target(input: &Path) -> Result<GuTarget, String> {
    if !input.exists() {
        return Err(format!("Target directory not found: {}", input.display()));
    }

    let (platform, mods_dir, romfs_dir) = if input.join("mhgurecomp.exe").is_file()
        || input.join("mhgugame.dll").is_file()
        || (input.join("mods").is_dir() && input.join("data").is_dir())
    {
        let romfs = input.join("data/romfs/nativeNX");
        (
            Platform::MhguRecomp,
            input.join("mods"),
            romfs.is_dir().then_some(romfs),
        )
    } else if input.join("atmosphere/contents/0100770008dd8000").exists() {
        (
            Platform::SwitchAtmosphere,
            input.join("atmosphere/contents/0100770008dd8000"),
            None,
        )
    } else if input
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("mods"))
    {
        let parent_romfs = input
            .parent()
            .map(|p| p.join("data/romfs/nativeNX"))
            .filter(|p| p.is_dir());
        (Platform::EmulatorModsDir, input.to_path_buf(), parent_romfs)
    } else if input.join("mods").is_dir() {
        (Platform::CustomModsDir, input.join("mods"), None)
    } else {
        (Platform::CustomModsDir, input.to_path_buf(), None)
    };

    let has_forge = mods_dir.join("Forge").is_dir()
        || mods_dir.join("exefs/subsdk9").is_file();
    let has_sdk = mods_dir
        .join("0-mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro")
        .is_file();

    let mut has_mhgu_de = false;
    let mut legacy_ol_mods = Vec::new();
    let legacy_names = [
        "estrellian",
        "zz-em149-beetles",
        "zz-em151-crabs",
        "zz-em151-aoi-hermitaur",
    ];
    if let Ok(rd) = fs::read_dir(&mods_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_dir() {
                continue;
            }
            let name = ent.file_name().to_string_lossy().to_string();
            if name.to_ascii_lowercase().contains("definitive")
                || p.join("romfs/nativeNX/mhgu_de").is_dir()
                || p.join("exefs/subsdk1").is_file()
            {
                has_mhgu_de = true;
            }
            if legacy_names.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                legacy_ol_mods.push(name);
            }
        }
    }

    Ok(GuTarget {
        mods_dir,
        romfs_dir,
        platform,
        has_forge,
        has_sdk,
        has_mhgu_de,
        legacy_ol_mods,
    })
}

/// Auto-discover common MHGURecomp / Ryujinx directories on Windows.
pub fn auto_discover_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("mhgurecomp.exe").is_file() {
            out.push(cwd.clone());
        }
        if let Some(p) = cwd.parent() {
            if p.join("mhgurecomp.exe").is_file() {
                out.push(p.to_path_buf());
            }
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let ryu = PathBuf::from(&appdata).join("Ryujinx/mods/contents/0100770008dd8000");
        if ryu.is_dir() {
            out.push(ryu);
        }
    }
    out
}
