//! MHOL-pansion One-Click Installer v1.2 (Zero-Asset / Zero-Cache / Dual-Track CN & EN)
//! - Double-click (no arguments): opens native Windows GUI window (zero external DLLs!)
//! - `--wizard`: interactive bilingual terminal wizard
//! - CLI flags (`--lang`, `--mode`, `--ol-client`, `--gu-dir`, etc.): full headless automation
mod cry_anim;
mod cry_audio;
mod cry_convert;
mod cry_fx;
mod cry_gear;
mod cry_monster;
mod gu_detect;
#[cfg(windows)]
mod gui;
mod install;
mod load_order;
mod mt_retarget;
mod nifs;
mod pak;
mod rar_stage;

use gu_detect::{auto_discover_candidates, inspect_target};
use install::{execute_install, InstallMode, InstallPlan, Lang, TextureQuality};
use std::env;
use std::io::{self, Write};
use std::path::PathBuf;

fn prompt(msg: &str) -> String {
    print!("{msg}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    line.trim().trim_matches('"').to_string()
}

fn default_recipes_dir() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let next_to_exe = dir.join("recipes");
            if next_to_exe.is_dir() {
                return next_to_exe;
            }
            if let Some(parent) = dir.parent() {
                let p = parent.join("recipes");
                if p.is_dir() {
                    return p;
                }
            }
        }
    }
    PathBuf::from("recipes")
}

fn print_help() {
    println!(
        r#"MHOL-pansion One-Click Installer v2.0.0 (Chapter 1 — Full Native Build)
Native Win32 GUI + One-Step Direct .rar/.ifs + Zero-Cache Synthesizer (EN & CN)

USAGE:
  mhol-pansion-installer.exe                  Launch native Windows GUI window (EN / 简体中文)
  mhol-pansion-installer.exe --wizard         Launch interactive terminal wizard
  mhol-pansion-installer.exe [OPTIONS]        Run headless CLI install

OPTIONS:
  --lang <en|zh>               UI language (default: en)
  --mode <en-standalone|cn>    en-standalone: auto-installs MIT 0-mhgu-sdk if missing + sorts load_order.txt
                               cn: content-only, reuses existing 0-mhgu-sdk
  --ol-client <PATH>           Path to legitimate local MHOL 2.0 client (.rar / .ifs folder / .pak / unpacked) [REQUIRED]
  --gu-dir <PATH>              Path to MHGURecomp root, Ryujinx mods dir, or Switch SD root [REQUIRED]
  --recipes <PATH>             Path to recipes/ directory (default: auto-detect next to exe)
  --modules <LIST|all>         Comma-separated: estrellian,beetles,aoi (default: all)
  --quality <hd|lite>          Texture profile: hd (PC 2048px) or lite (Mobile/Switch 512px) (default: hd)
  --force                      Force rebuild of all ARCs/quests even when incremental state matches
  --clean-rar-cache            Delete temporary .mhol-ifs-cache/ after installing from a .rar archive
  --local-asset-cache <PATH>   Optional local pre-built mods/ cache (fast-path retargeting)
  --converter <PATH>           Optional external asset converter binary/script
  --allow-encrypted-pak        Allow metadata/plugin deploy when only encrypted .pak headers are present
  --help, -h                   Show this help
"#
    );
}

fn parse_modules(spec: &str) -> Vec<String> {
    if spec.eq_ignore_ascii_case("all") || spec.trim().is_empty() {
        return vec![
            "mhol-estrellian".into(),
            "mhol-beetles".into(),
            "mhol-aoi-hermitaur".into(),
        ];
    }
    let mut out = Vec::new();
    for tok in spec.split(',') {
        match tok.trim().to_ascii_lowercase().as_str() {
            "estrellian" | "mhol-estrellian" | "1" => out.push("mhol-estrellian".into()),
            "beetles" | "lightenna" | "mhol-beetles" | "2" => out.push("mhol-beetles".into()),
            "aoi" | "hermitaur" | "gonngenn" | "mhol-aoi-hermitaur" | "3" => {
                out.push("mhol-aoi-hermitaur".into())
            }
            _ => {}
        }
    }
    out
}

fn run_wizard() -> Result<InstallPlan, String> {
    println!("================================================================");
    println!("   MHOL-pansion Installer v2.0.0  |  怪物猎人OL 扩展包一键安装器");
    println!("================================================================\n");

    let lang_in = prompt("Choose language / 选择语言 [1=English (default), 2=简体中文]: ");
    let lang = if lang_in == "2" || lang_in.eq_ignore_ascii_case("zh") {
        Lang::Zh
    } else {
        Lang::En
    };
    let zh = lang == Lang::Zh;

    let mode_in = prompt(if zh {
        "安装模式 [1=中文生态模式(默认), 2=英文开箱模式(自动部署MIT版SDK)]: "
    } else {
        "Install mode [1=EN Standalone (default), 2=CN Ecosystem]: "
    });
    let mode = if zh {
        if mode_in == "2" { InstallMode::EnStandalone } else { InstallMode::CnEcosystem }
    } else if mode_in == "2" {
        InstallMode::CnEcosystem
    } else {
        InstallMode::EnStandalone
    };

    let ol_path = prompt(if zh {
        "请输入本机合法 MHOL 客户端目录路径: "
    } else {
        "Enter path to your legitimate local MHOL 2.0 client folder: "
    });
    if ol_path.is_empty() {
        return Err("MHOL client path is required.".into());
    }

    let candidates = auto_discover_candidates();
    let gu_prompt = if let Some(first) = candidates.first() {
        format!("MHGU folder [Enter for {}]: ", first.display())
    } else {
        "MHGURecomp / Ryujinx / Switch SD folder: ".into()
    };
    let gu_in = prompt(&gu_prompt);
    let gu_path = if gu_in.is_empty() {
        candidates.first().cloned().ok_or("MHGU target directory is required.")?
    } else {
        PathBuf::from(gu_in)
    };

    let mod_in = prompt("Modules [all (default), or comma list: estrellian,beetles,aoi]: ");
    let q_in = prompt("Texture profile [1=HD (default), 2=Lite]: ");
    let quality = if q_in == "2" || q_in.eq_ignore_ascii_case("lite") {
        TextureQuality::Lite
    } else {
        TextureQuality::Hd
    };

    let target = inspect_target(&gu_path)?;
    Ok(InstallPlan {
        lang,
        mode,
        quality,
        recipes_dir: default_recipes_dir(),
        ol_client_dir: PathBuf::from(ol_path),
        target,
        selected_modules: parse_modules(&mod_in),
        allow_encrypted_pak_metadata_only: false,
        force_rebuild_assets: false,
        clean_rar_cache: false,
        asset_converter: None,
        local_asset_cache: None,
    })
}

fn parse_cli(args: &[String]) -> Result<InstallPlan, String> {
    let mut lang = Lang::En;
    let mut mode = InstallMode::EnStandalone;
    let mut quality = TextureQuality::Hd;
    let mut ol_client: Option<PathBuf> = None;
    let mut gu_dir: Option<PathBuf> = None;
    let mut recipes = default_recipes_dir();
    let mut modules_spec = String::from("all");
    let mut allow_enc = false;
    let mut force_rebuild = false;
    let mut clean_rar_cache = false;
    let mut converter: Option<PathBuf> = None;
    let mut local_cache: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            "--lang" if i + 1 < args.len() => {
                lang = if args[i + 1].eq_ignore_ascii_case("zh") { Lang::Zh } else { Lang::En };
                i += 2;
            }
            "--mode" if i + 1 < args.len() => {
                mode = if args[i + 1].eq_ignore_ascii_case("cn")
                    || args[i + 1].eq_ignore_ascii_case("cn-ecosystem")
                {
                    InstallMode::CnEcosystem
                } else {
                    InstallMode::EnStandalone
                };
                i += 2;
            }
            "--quality" if i + 1 < args.len() => {
                quality = if args[i + 1].eq_ignore_ascii_case("lite") {
                    TextureQuality::Lite
                } else {
                    TextureQuality::Hd
                };
                i += 2;
            }
            "--ol-client" if i + 1 < args.len() => {
                ol_client = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--gu-dir" if i + 1 < args.len() => {
                gu_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--recipes" if i + 1 < args.len() => {
                recipes = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--modules" if i + 1 < args.len() => {
                modules_spec = args[i + 1].clone();
                i += 2;
            }
            "--converter" if i + 1 < args.len() => {
                converter = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--local-asset-cache" if i + 1 < args.len() => {
                local_cache = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--allow-encrypted-pak" => {
                allow_enc = true;
                i += 1;
            }
            "--force" => {
                force_rebuild = true;
                i += 1;
            }
            "--clean-rar-cache" => {
                clean_rar_cache = true;
                i += 1;
            }
            other => return Err(format!("Unknown argument: {other} (try --help)")),
        }
    }

    let ol_client_dir = ol_client.ok_or("Missing --ol-client <PATH>")?;
    let gu_path = gu_dir.ok_or("Missing --gu-dir <PATH>")?;
    let target = inspect_target(&gu_path)?;
    Ok(InstallPlan {
        lang,
        mode,
        quality,
        recipes_dir: recipes,
        ol_client_dir,
        target,
        selected_modules: parse_modules(&modules_spec),
        allow_encrypted_pak_metadata_only: allow_enc,
        force_rebuild_assets: force_rebuild,
        clean_rar_cache,
        asset_converter: converter,
        local_asset_cache: local_cache,
    })
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() >= 3 && args[1] == "--probe" {
        let dir = PathBuf::from(&args[2]);
        let queries = args.get(3).map(|s| s.as_str()).unwrap_or("");
        match pak::ClientIndex::open(&dir) {
            Ok(idx) => {
                println!("Indexed {} files (ifs={}, pak={})", idx.probe(&[]).indexed_files, idx.ifs_count, idx.pak_count);
                for q in queries.split(',') {
                    let (pref, suf) = q.split_once('|').unwrap_or((q, ""));
                    let hits = idx.list_matching(pref, suf);
                    println!("--- Query ({pref:?}, {suf:?}): {} matches ---", hits.len());
                    for h in hits.iter().take(12) {
                        println!("  {h}");
                    }
                }
            }
            Err(e) => eprintln!("Probe error: {e}"),
        }
        return;
    }
    if args.len() <= 1 {
        #[cfg(windows)]
        {
            if let Err(e) = gui::launch_gui(default_recipes_dir()) {
                eprintln!("[ERROR] {e}");
                std::process::exit(1);
            }
            return;
        }
    }
    let plan = if args.len() == 2 && args[1] == "--wizard" {
        run_wizard()
    } else {
        parse_cli(&args)
    };

    if let Err(e) = plan.and_then(|p| execute_install(&p)) {
        eprintln!("\n[ERROR] {e}");
        std::process::exit(1);
    }
}
