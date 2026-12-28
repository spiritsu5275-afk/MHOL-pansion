//! Core installation, zero-cache stage/quest/monster synthesis, MT Framework binary retargeting,
//! incremental state cache, and dual-track CN/EN coexistence engine (v1.2).
use crate::cry_convert::verify_cry_monster_chr;
use crate::cry_gear::build_gear_for_modules;
use crate::cry_monster::{MonsterBuildContext, build_monsters_for_modules};
use crate::gu_detect::{GuTarget, Platform};
use crate::load_order::update_load_order;
use crate::mt_retarget::{
    IdRemap, MonstersSpecFile, OtomoSpecFile, QuestsSpecFile, build_m91_stage_from_gu_romfs,
    retarget_enemy_arc, retarget_m61_to_m91, retarget_quest_arc, synthesize_monster_from_client,
    synthesize_otomo_set_from_gu_romfs, synthesize_quest_from_gu_template,
};
use crate::pak::{ClientIndex, ClientKind};
use crate::rar_stage::prepare_client_source;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const VERSION: &str = "2.0.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Zh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    EnStandalone, // Auto-provisions MIT 0-mhgu-sdk if missing + sorts load_order.txt
    CnEcosystem,  // Content-only, reuses user's existing 0-mhgu-sdk
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureQuality {
    Hd,
    Lite,
}

impl TextureQuality {
    pub fn max_dim(self) -> u32 {
        match self {
            TextureQuality::Hd => 2048,
            TextureQuality::Lite => 512,
        }
    }
}

#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub lang: Lang,
    pub mode: InstallMode,
    pub quality: TextureQuality,
    pub recipes_dir: PathBuf,
    pub ol_client_dir: PathBuf,
    pub target: GuTarget,
    pub selected_modules: Vec<String>,
    pub allow_encrypted_pak_metadata_only: bool,
    pub force_rebuild_assets: bool,
    pub clean_rar_cache: bool,
    pub asset_converter: Option<PathBuf>,
    /// Optional local pre-converted staging/mods root to fast-path retarget ARCs/quests/audio/gear.
    pub local_asset_cache: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct InstallState {
    project: String,
    version: String,
    mode: String,
    quality: String,
    modules: Vec<String>,
    ol_client: String,
}

pub fn module_ol_requirements(id: &str) -> &'static [&'static str] {
    match id {
        // Real MHOL 2.0 client asset paths (verified against retail IIPS .ifs & unpacked Rebuild):
        // - Estrellian base & variants share em013a.chr + em013_skeleton.chr with variant textures
        // - Lightenna & Poikilos share em049.chr + em049_skeleton.chr with em049_u01 textures
        // - Gonngenn Hermitaur is em010_u02 in MHOL (GU em151_02)
        "mhol-estrellian" => &[
            "objects/characters/monster/em013/em013a.chr",
            "objects/characters/monster/em013/em013_skeleton.chr",
            "objects/characters/monster/em013_u01/em013_hair_diff.dds",
        ],
        "mhol-beetles" => &[
            "objects/characters/monster/em049/em049.chr",
            "objects/characters/monster/em049/em049_skeleton.chr",
            "objects/characters/monster/em049_u01/em049_u01_uvmap2.dds",
        ],
        "mhol-aoi-hermitaur" => &["objects/characters/monster/em010_u02/em010_u02.chr"],
        _ => &[],
    }
}

pub fn expand_dependencies(selected: &[String]) -> Vec<String> {
    let mut set = BTreeSet::new();
    set.insert("mhol-core".to_string());
    for m in selected {
        set.insert(m.clone());
        if m == "mhol-estrellian" {
            set.insert("mhol-maps".to_string());
        }
    }
    let order = [
        "mhol-core",
        "mhol-maps",
        "mhol-estrellian",
        "mhol-beetles",
        "mhol-aoi-hermitaur",
    ];
    order
        .iter()
        .filter(|x| set.contains(**x))
        .map(|x| (*x).to_string())
        .collect()
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<usize, String> {
    if !src.is_dir() {
        return Ok(0);
    }
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    let mut count = 0usize;
    for ent in fs::read_dir(src).map_err(|e| format!("readdir {}: {e}", src.display()))? {
        let ent = ent.map_err(|e| e.to_string())?;
        let p = ent.path();
        let target = dst.join(ent.file_name());
        if p.is_dir() {
            count += copy_dir_recursive(&p, &target)?;
        } else if p.is_file() {
            fs::copy(&p, &target)
                .map_err(|e| format!("copy {} -> {}: {e}", p.display(), target.display()))?;
            count += 1;
        }
    }
    Ok(count)
}

fn plugin_file_for(mod_id: &str) -> Option<&'static str> {
    match mod_id {
        "mhol-core" => Some("mhol_core.nro"),
        "mhol-estrellian" => Some("mhol_estrellian.nro"),
        "mhol-beetles" => Some("mhol_beetles.nro"),
        "mhol-aoi-hermitaur" => Some("mhol_aoi_hermitaur.nro"),
        _ => None,
    }
}

fn recipe_subdir_for(mod_id: &str) -> Option<&'static str> {
    match mod_id {
        "mhol-estrellian" => Some("estrellian"),
        "mhol-beetles" => Some("beetles"),
        "mhol-aoi-hermitaur" => Some("aoi_hermitaur"),
        _ => None,
    }
}

fn module_legacy_quests(mod_id: &str) -> &'static [u32] {
    match mod_id {
        "mhol-estrellian" => &[10011397, 10011398, 10011399, 10011400],
        "mhol-beetles" => &[10014997, 10014998, 10014999],
        "mhol-aoi-hermitaur" => &[10015103, 10015113],
        _ => &[],
    }
}

fn module_enemy_arcs(mod_id: &str) -> &'static [&'static str] {
    match mod_id {
        "mhol-estrellian" => &[
            "em113_00.arc",
            "em113_01.arc",
            "em113_02.arc",
            "em113_03.arc",
            "em113_04.arc",
            "em113_05.arc",
        ],
        "mhol-beetles" => &["em149_00.arc", "em149_01.arc"],
        "mhol-aoi-hermitaur" => &["em151_02.arc"],
        _ => &[],
    }
}

fn legacy_cache_dir_for(cache_root: &Path, mod_id: &str) -> Option<PathBuf> {
    let candidates: &[&str] = match mod_id {
        "mhol-estrellian" => &[
            "estrellian/romfs/nativeNX",
            "estrellian",
            "zz-ol-expansion/romfs/nativeNX",
        ],
        "mhol-beetles" => &[
            "zz-em149-beetles/romfs/nativeNX",
            "zz-em149-beetles",
            "zz-ol-expansion/romfs/nativeNX",
        ],
        "mhol-aoi-hermitaur" => &[
            "zz-em151-aoi-hermitaur/romfs/nativeNX",
            "zz-em151-crabs/romfs/nativeNX",
            "zz-ol-expansion/romfs/nativeNX",
        ],
        _ => &[],
    };
    for c in candidates {
        let p = cache_root.join(c);
        if p.join("arc").is_dir() {
            return Some(p);
        }
    }
    None
}

fn retarget_cached_module_assets(
    mod_id: &str,
    src_native: &Path,
    dst_native: &Path,
    qmap: &HashMap<u32, u32>,
    imap: &HashMap<u16, u16>,
    log: &mut dyn FnMut(String),
) -> Result<(), String> {
    let mut hagi_edits = 0usize;
    let dst_enemy = dst_native.join("arc/enemy");
    fs::create_dir_all(&dst_enemy).map_err(|e| e.to_string())?;
    for arc_name in module_enemy_arcs(mod_id) {
        let src = src_native.join("arc/enemy").join(arc_name);
        if src.is_file() {
            let raw = fs::read(&src).map_err(|e| format!("read {}: {e}", src.display()))?;
            let (out, n) = retarget_enemy_arc(&raw, imap)
                .map_err(|e| format!("retarget {arc_name}: {e}"))?;
            hagi_edits += n;
            fs::write(dst_enemy.join(arc_name), out).map_err(|e| e.to_string())?;
        }
    }

    let mut misc_files = 0usize;
    if mod_id == "mhol-aoi-hermitaur" {
        for rel in ["arc/mhol/em151_fx.arc", "GUI/mhol/species/em151_02.tex"] {
            let s = src_native.join(rel);
            if s.is_file() {
                let d = dst_native.join(rel);
                fs::create_dir_all(d.parent().unwrap()).map_err(|e| e.to_string())?;
                fs::copy(&s, &d).map_err(|e| e.to_string())?;
                misc_files += 1;
            }
        }
        misc_files += copy_dir_recursive(
            &src_native.join("arc/mhol/kdx"),
            &dst_native.join("arc/mhol/kdx"),
        )?;
    } else {
        for sub in ["arc/mhol", "GUI", "sound"] {
            misc_files += copy_dir_recursive(&src_native.join(sub), &dst_native.join(sub))?;
        }
    }

    let mut rem_edits = 0usize;
    let mut q_built = 0usize;
    for &old_q in module_legacy_quests(mod_id) {
        let Some(&new_q) = qmap.get(&old_q) else {
            continue;
        };
        let src_q = src_native.join(format!("loc/arc/quest/q{old_q}.arc"));
        if src_q.is_file() {
            let raw = fs::read(&src_q).map_err(|e| e.to_string())?;
            rem_edits += retarget_quest_arc(&raw, old_q, new_q, imap, dst_native)
                .map_err(|e| format!("retarget quest {old_q}->{new_q}: {e}"))?;
            q_built += 1;
        }
    }

    log(format!(
        "        -> retargeted cache: {} enemy ARC(s) (hagi remaps={}), {} quest(s) (REM remaps={}), {} gear/FX/GUI/audio files",
        module_enemy_arcs(mod_id).len(),
        hagi_edits,
        q_built,
        rem_edits,
        misc_files
    ));
    Ok(())
}

fn load_prev_state(mods_dir: &Path) -> Option<InstallState> {
    let raw = fs::read_to_string(mods_dir.join("mhol-core/.mhol-pansion-state.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn execute_install_with_log(
    plan: &InstallPlan,
    log: &mut dyn FnMut(String),
) -> Result<(), String> {
    let zh = plan.lang == Lang::Zh;
    let modules = expand_dependencies(&plan.selected_modules);
    let remap = IdRemap::load(&plan.recipes_dir).map_err(|e| format!("load id_remap.json: {e}"))?;
    let qmap = remap.quest_map();
    let imap = remap.item_map();
    let quests_spec = QuestsSpecFile::load(&plan.recipes_dir).ok();
    let monsters_spec = MonstersSpecFile::load(&plan.recipes_dir).ok();
    let otomo_spec = OtomoSpecFile::load(&plan.recipes_dir).ok();

    // 1. One-step archive staging (.rar/.7z -> .mhol-ifs-cache) + legal client verification
    log(if zh {
        format!(
            "[1/5] 正在校验本机合法 MHOL 客户端: {}",
            plan.ol_client_dir.display()
        )
    } else {
        format!(
            "[1/5] Verifying local legitimate MHOL client: {}",
            plan.ol_client_dir.display()
        )
    });
    let staged_rar = prepare_client_source(&plan.ol_client_dir, zh, log)?;
    let idx = ClientIndex::open(&staged_rar.effective_client_dir)?;
    let req_pairs: Vec<(&str, &[&str])> = modules
        .iter()
        .map(|m| (m.as_str(), module_ol_requirements(m)))
        .filter(|(_, reqs)| !reqs.is_empty())
        .collect();
    let probe = idx.probe(&req_pairs);

    match probe.kind {
        ClientKind::NifsArchive {
            ifs_count,
            base_ifs_count,
        } => {
            log(format!(
                "      Client type: Retail MHOL IIPS .ifs archives ({ifs_count} .ifs, base={base_ifs_count}, indexed={})",
                probe.indexed_files
            ));
        }
        ClientKind::PakArchive {
            pak_count,
            encrypted_paks,
        } => {
            log(format!(
                "      Client type: CryEngine PAK archives ({pak_count} .pak, encrypted={encrypted_paks}, indexed={})",
                probe.indexed_files
            ));
        }
        ClientKind::UnpackedDirectory => {
            log(format!(
                "      Client type: Unpacked MHOL directory (indexed={})",
                probe.indexed_files
            ));
        }
        ClientKind::Hybrid {
            pak_count,
            ifs_count,
            encrypted_paks,
        } => {
            log(format!(
                "      Client type: Hybrid (.ifs={ifs_count}, .pak={pak_count}, encrypted={encrypted_paks}, indexed={})",
                probe.indexed_files
            ));
        }
    }

    if !probe.missing_by_module.is_empty() {
        let encrypted_only = matches!(
            probe.kind,
            ClientKind::PakArchive { encrypted_paks, .. } if encrypted_paks > 0
        );
        if encrypted_only && plan.allow_encrypted_pak_metadata_only {
            log(if zh {
                "      [提示] 检测到加密 .pak 容器，已按参数继续部署插件与配方。".into()
            } else {
                "      [NOTE] Encrypted .pak container detected; proceeding with plugin/recipe deployment.".into()
            });
        } else {
            let mut msg = if zh {
                String::from("合法 MHOL 客户端校验未通过，缺少以下必需源资产：\n")
            } else {
                String::from(
                    "Legitimate MHOL client verification failed — missing required source assets:\n",
                )
            };
            for (m, miss) in &probe.missing_by_module {
                msg.push_str(&format!("  - {m}: {}\n", miss.join(", ")));
            }
            if probe.has_unextracted_rar && !probe.has_base_ifs {
                msg.push_str(if zh {
                    "\n提示：检测到该目录下存在未解压的大型 .rar/.7z 客户端压缩包（例如 MHO_FullDirectory_Final.rar），且当前 iipsdownload/ 中缺少 base_000*.ifs 基础数据！\n请先解压压缩包（或运行 mhobundle.exe 安装完成后，选择包含 base_000*.ifs 的游戏目录；无需手动解包 .ifs，安装器会直接流式读取 .ifs！）。\n"
                } else {
                    "\nHint: Detected an unextracted MHOL client archive (e.g. MHO_FullDirectory_Final.rar) and missing base_000*.ifs packages!\nPlease extract the .rar first (or finish running mhobundle.exe and select the installed Game / TencentGame\\Monster Hunter Online folder containing base_000*.ifs — you do NOT need to unpack .ifs files!).\n"
                });
            } else if encrypted_only {
                msg.push_str(if zh {
                    "\n提示：检测到加密 .pak 文件，请指向含 base_*.ifs 的原版客户端或已解包目录。\n"
                } else {
                    "\nHint: Encrypted .pak files detected. Please point to your retail IIPS (.ifs) or unpacked MHOL 2.0 client directory.\n"
                });
            }
            return Err(msg);
        }
    } else {
        let mut verified_bytes = 0usize;
        let mut total_chunks = 0usize;
        let mut skel_hits = 0usize;
        let mut mesh_hits = 0usize;
        for (_, reqs) in &req_pairs {
            if let Some(&first_chr) = reqs.first() {
                if let Ok(summary) = verify_cry_monster_chr(&idx, first_chr) {
                    verified_bytes += summary.byte_len;
                    total_chunks += summary.chunk_count;
                    if summary.has_skeleton {
                        skel_hits += 1;
                    }
                    if summary.has_mesh {
                        mesh_hits += 1;
                    }
                }
            }
        }
        log(if zh {
            format!(
                "      校验通过：已确认源资产存在 ({:?}, {} 字节, {} CryChunks, 骨架={skel_hits}/网格={mesh_hits})",
                probe.verified_modules, verified_bytes, total_chunks
            )
        } else {
            format!(
                "      Verified: all required source assets present ({:?}, {} bytes, {} CryChunks, skel={skel_hits}/mesh={mesh_hits})",
                probe.verified_modules, verified_bytes, total_chunks
            )
        });
    }

    // 2. Coexistence & Platform Diagnostics
    log(if zh {
        format!(
            "[2/5] 检查目标 MHGU 目录 ({:?}): {} [SDK={}, Forge={}, DE={}]",
            plan.target.platform,
            plan.target.mods_dir.display(),
            plan.target.has_sdk,
            plan.target.has_forge,
            plan.target.has_mhgu_de
        )
    } else {
        format!(
            "[2/5] Checking target MHGU directory ({:?}): {} [SDK={}, Forge={}, DE={}]",
            plan.target.platform,
            plan.target.mods_dir.display(),
            plan.target.has_sdk,
            plan.target.has_forge,
            plan.target.has_mhgu_de
        )
    });
    if plan.target.has_mhgu_de {
        log(if zh {
            "      [兼容检测] 已检测到 MHGU Definitive Edition：请确保 MHGURecomp >= v0.22.4 且 DE >= v6.0.0。".into()
        } else {
            "      [Coexistence] MHGU Definitive Edition detected! Ensure MHGURecomp >= v0.22.4 & DE >= v6.0.0.".into()
        });
    }
    if !plan.target.legacy_ol_mods.is_empty() {
        log(if zh {
            format!(
                "      [注意] 检测到旧版单怪目录 {:?}：请先卸下旧装备并停用旧目录。",
                plan.target.legacy_ol_mods
            )
        } else {
            format!(
                "      [Warning] Legacy standalone OL mods detected {:?}: unequip old gear & disable legacy folders.",
                plan.target.legacy_ol_mods
            )
        });
    }

    // 3. Provision 0-mhgu-sdk (EN Standalone auto-deploys MIT SDK if missing; CN preserves user SDK)
    let mods_dir = &plan.target.mods_dir;
    fs::create_dir_all(mods_dir).map_err(|e| format!("mkdir {}: {e}", mods_dir.display()))?;
    log(if zh {
        "[3/5] 配置运行时前置 (0-mhgu-sdk / Forge)...".into()
    } else {
        "[3/5] Provisioning runtime prerequisites (0-mhgu-sdk / Forge)...".into()
    });
    let sdk_dst = mods_dir.join("0-mhgu-sdk");
    let sdk_nro = sdk_dst.join("romfs/nativeNX/plugins/mhgu-sdk.nro");
    match plan.mode {
        InstallMode::EnStandalone => {
            if sdk_nro.is_file() {
                log("      Existing 0-mhgu-sdk detected — preserving your current version.".into());
            } else {
                let bundled_sdk = plan.recipes_dir.join("runtime/0-mhgu-sdk");
                if bundled_sdk.is_dir() {
                    let n = copy_dir_recursive(&bundled_sdk, &sdk_dst)?;
                    log(format!(
                        "      Auto-installed bundled 0-mhgu-sdk ({n} files, MIT License — super-wzk/mhgu-mods)."
                    ));
                } else {
                    log("      [Notice] Bundled 0-mhgu-sdk runtime not found in recipes/runtime/0-mhgu-sdk.".into());
                }
            }
            if !plan.target.has_forge && plan.target.platform == Platform::MhguRecomp {
                log("      [Notice] Forge folder not found in mods/. Enable MHGU-Forge in MHGURecomp.".into());
            }
        }
        InstallMode::CnEcosystem => {
            if sdk_nro.is_file() {
                log("      已检测到现有 0-mhgu-sdk，中文生态模式保持原样不覆盖。".into());
            } else {
                log("      [提示] 目标目录尚未安装 0-mhgu-sdk，请先启用 0-mhgu-sdk（2026-12-25+ 版本）。".into());
            }
        }
    }

    // Incremental cache check: skip heavy asset re-synthesis when unchanged (always refresh plugins & tables)
    let prev_state = load_prev_state(mods_dir);
    let current_client_str = plan.ol_client_dir.display().to_string();
    let current_quality_str = format!("{:?}", plan.quality);
    let can_reuse_assets = !plan.force_rebuild_assets
        && prev_state.as_ref().is_some_and(|st| {
            st.version.starts_with("2.")
                && st.ol_client == current_client_str
                && st.quality == current_quality_str
        });
    let same_installer_ver = prev_state
        .as_ref()
        .is_some_and(|st| st.version == VERSION);

    // 4. Deploy plugins, remapped bilingual tables, zero-cache m91 stage, quests, and monsters
    log(if zh {
        format!(
            "[4/5] 部署插件、双语新号段表与零缓存资产合成 ({:?}, 增量复用={})...",
            plan.quality, can_reuse_assets
        )
    } else {
        format!(
            "[4/5] Deploying plugins, bilingual tables & zero-cache asset synthesis ({:?}, incremental={})...",
            plan.quality, can_reuse_assets
        )
    });
    let plugins_src = plan.recipes_dir.join("plugins");
    for mod_id in &modules {
        let mod_native = mods_dir.join(mod_id).join("romfs/nativeNX");
        fs::create_dir_all(&mod_native).map_err(|e| e.to_string())?;

        if let Some(nro_name) = plugin_file_for(mod_id) {
            let src_nro = plugins_src.join(nro_name);
            if !src_nro.is_file() {
                return Err(format!("Missing prebuilt plugin: {}", src_nro.display()));
            }
            let dst_plugins = mod_native.join("plugins");
            fs::create_dir_all(&dst_plugins).map_err(|e| e.to_string())?;
            fs::copy(&src_nro, dst_plugins.join(nro_name))
                .map_err(|e| format!("copy {nro_name}: {e}"))?;
        }

        if mod_id == "mhol-maps" {
            let m91_marker = mod_native.join("arc/stage/m91d/m91d.arc");
            if can_reuse_assets && m91_marker.is_file() {
                log("      + mhol-maps: incremental cache hit (m91d already built)".into());
                continue;
            }
            let mut built_stage = 0usize;
            if let Some(cache_root) = &plan.local_asset_cache {
                if let Some(est_src) = legacy_cache_dir_for(cache_root, "mhol-estrellian") {
                    if est_src.join("arc/stage/m61d").is_dir() {
                        built_stage = retarget_m61_to_m91(&est_src, &mod_native)
                            .map_err(|e| format!("retarget m61d->m91d: {e}"))?;
                        log(format!(
                            "      + mhol-maps: retargeted m61d -> m91d ({built_stage} stage/UI ARCs)"
                        ));
                    }
                }
            }
            if built_stage == 0 {
                if let Some(gu_romfs) = &plan.target.romfs_dir {
                    if gu_romfs.join("arc/stage/m01n").is_dir() {
                        built_stage = build_m91_stage_from_gu_romfs(gu_romfs, &mod_native)
                            .map_err(|e| format!("build m91d from GU romfs: {e}"))?;
                        log(format!(
                            "      + mhol-maps: zero-asset native m91d (Dunes Night) built from local GU romfs m01n ({built_stage} ARCs)"
                        ));
                    } else {
                        log("      + mhol-maps: scaffold ready (supply GU romfs m01n to synthesize m91d)".into());
                    }
                } else {
                    log("      + mhol-maps: scaffold ready (no local GU romfs detected)".into());
                }
            }
            continue;
        }

        if let Some(sub) = recipe_subdir_for(mod_id) {
            let src_tbl = plan.recipes_dir.join(sub).join("table");
            let n = copy_dir_recursive(&src_tbl, &mod_native.join("table"))?;
            log(format!(
                "      + {mod_id}: plugin + {n} remapped bilingual table files"
            ));

            let has_existing_enemy = module_enemy_arcs(mod_id)
                .first()
                .is_some_and(|a| mod_native.join("arc/enemy").join(a).is_file());
            // When upgrading from v2.0.0 -> v2.0.1, automatically rebuild mhol-estrellian monster ARCs
            // (fixes butterfly scale/rig/clips, em113_00 FX off-by-1 shift, nb3flyblade 3D mesh, blend mode & breakable sub-groups)
            // while preserving already-built mhol-beetles, mhol-aoi-hermitaur, mhol-maps, and 185 gear ARCs!
            let needs_estrellian_hotfix = !same_installer_ver
                && mod_id == "mhol-estrellian"
                && prev_state
                    .as_ref()
                    .is_some_and(|st| st.version == "2.0.0");
            if can_reuse_assets && has_existing_enemy && !needs_estrellian_hotfix {
                // When upgrading from an older installer version,
                // refresh lightweight quests & missing Palico ARCs while keeping heavy monster ARCs!
                if !same_installer_ver {
                    let mut q_fixed = 0usize;
                    if let (Some(gu_romfs), Some(qspec_file)) = (&plan.target.romfs_dir, &quests_spec) {
                        for q in qspec_file.quests.iter().filter(|q| q.module == *mod_id) {
                            if synthesize_quest_from_gu_template(gu_romfs, q, &mod_native).is_ok() {
                                q_fixed += 1;
                            }
                        }
                    }
                    let mut o_fixed = 0usize;
                    if let (Some(gu_romfs), Some(ospec_file)) = (&plan.target.romfs_dir, &otomo_spec) {
                        for o in ospec_file.sets.iter().filter(|o| o.module == *mod_id) {
                            let h_arc = mod_native.join(format!("arc/otomo/mod/{:03}/h.arc", o.model_id));
                            if !h_arc.is_file() {
                                if let Ok(n) = synthesize_otomo_set_from_gu_romfs(gu_romfs, o, &mod_native) {
                                    o_fixed += n;
                                }
                            }
                        }
                    }
                    log(format!(
                        "        -> version upgrade refresh: rebuilt {q_fixed} quests + {o_fixed} Palico ARCs, kept heavy monster ARCs"
                    ));
                } else {
                    log(format!(
                        "        -> incremental cache hit: refreshed plugin & tables, kept built ARCs"
                    ));
                }
                continue;
            }
            if needs_estrellian_hotfix {
                if let Some(gu_r) = plan.target.romfs_dir.as_deref().filter(|r| {
                    r.join("arc/weapon/w00/005.arc").is_file()
                        && r.join("arc/player/quest/w00.arc").is_file()
                        && r.join("arc/enemy/em007_00.arc").is_file()
                }) {
                    let mctx = MonsterBuildContext {
                        idx: &idx,
                        recipes_dir: &plan.recipes_dir,
                        gu_romfs_nx: gu_r,
                        dst_nx: &mod_native,
                        max_tex_dim: plan.quality.max_dim(),
                    };
                    let single_mod = vec![mod_id.clone()];
                    let n_fixed = build_monsters_for_modules(&mctx, &single_mod, log)
                        .map_err(|e| format!("hotfix rebuild v2.0.1 monsters for {mod_id}: {e:#}"))?;
                    log(format!(
                        "        -> v2.0.1 hotfix upgrade: rebuilt {n_fixed} Estrellian monster ARCs (kept existing gear & quests)"
                    ));
                    continue;
                }
            }

            if let Some(cache_root) = &plan.local_asset_cache {
                if let Some(src_native) = legacy_cache_dir_for(cache_root, mod_id) {
                    retarget_cached_module_assets(
                        mod_id,
                        &src_native,
                        &mod_native,
                        &qmap,
                        &imap,
                        log,
                    )?;
                    continue;
                }
            }

            // Pure Zero-Cache Local Build Path:
            // (a) Synthesize quests directly from local GU romfs templates + recipes/quests_spec.json
            let mut synth_quests = 0usize;
            let mut synth_rem_items = 0usize;
            if let (Some(gu_romfs), Some(qspec_file)) = (&plan.target.romfs_dir, &quests_spec) {
                for q in qspec_file.quests.iter().filter(|q| q.module == *mod_id) {
                    match synthesize_quest_from_gu_template(gu_romfs, q, &mod_native) {
                        Ok(rem_n) => {
                            synth_quests += 1;
                            synth_rem_items += rem_n;
                        }
                        Err(e) => {
                            log(format!(
                                "        [note] quest q{} template skip: {e}",
                                q.quest_id
                            ));
                        }
                    }
                }
            }

            // (b) Full v2.0 Zero-Asset Native Monster + Animation + FX + Audio + 185 Gear Build
            let mut synth_monsters = 0usize;
            let mut synth_gear = 0usize;
            let has_v20_recipes = plan.recipes_dir.join("combat_tables.bin.z").is_file()
                && plan.recipes_dir.join("monster_builds.json.z").is_file()
                && plan.recipes_dir.join("fx_builds.json.z").is_file();
            let full_gu_romfs = plan.target.romfs_dir.as_deref().filter(|r| {
                r.join("arc/weapon/w00/005.arc").is_file()
                    && r.join("arc/player/quest/w00.arc").is_file()
                    && r.join("arc/enemy/em007_00.arc").is_file()
            });

            if has_v20_recipes && full_gu_romfs.is_some() {
                let gu_r = full_gu_romfs.unwrap();
                let mctx = MonsterBuildContext {
                    idx: &idx,
                    recipes_dir: &plan.recipes_dir,
                    gu_romfs_nx: gu_r,
                    dst_nx: &mod_native,
                    max_tex_dim: plan.quality.max_dim(),
                };
                let single_mod = vec![mod_id.clone()];
                synth_monsters = build_monsters_for_modules(&mctx, &single_mod, log)
                    .map_err(|e| format!("build v2.0 monsters for {mod_id}: {e:#}"))?;

                if plan.recipes_dir.join("gear_builds.json.z").is_file() {
                    synth_gear = build_gear_for_modules(
                        &idx,
                        &plan.recipes_dir,
                        gu_r,
                        &mod_native,
                        &single_mod,
                        plan.quality.max_dim(),
                        log,
                    )
                    .map_err(|e| format!("build v2.0 gear for {mod_id}: {e:#}"))?;
                }
            } else if let Some(mspec_file) = &monsters_spec {
                // Lightweight fallback when GU romfs base templates are unavailable (e.g. unit test fixtures)
                for m in mspec_file.monsters.iter().filter(|m| m.module == *mod_id) {
                    if let Ok(true) = synthesize_monster_from_client(
                        &idx,
                        plan.target.romfs_dir.as_deref(),
                        m,
                        plan.quality.max_dim(),
                        &mod_native,
                    ) {
                        synth_monsters += 1;
                    }
                }
            }

            // (c) Zero-asset Palico (Otomo) armor & weapon ARCs directly from local GU romfs
            let mut synth_otomo = 0usize;
            if let (Some(gu_romfs), Some(ospec_file)) = (&plan.target.romfs_dir, &otomo_spec) {
                for o in ospec_file.sets.iter().filter(|o| o.module == *mod_id) {
                    if let Ok(n_arc) = synthesize_otomo_set_from_gu_romfs(gu_romfs, o, &mod_native) {
                        synth_otomo += n_arc;
                    }
                }
            }

            if synth_quests > 0 || synth_monsters > 0 || synth_gear > 0 || synth_otomo > 0 {
                log(format!(
                    "        -> zero-cache v2.0 build: {synth_monsters} monster ARC(s), {synth_gear} weapon/armor ARC(s), {synth_quests} quest(s) (REM items={synth_rem_items}, max_dim={}), {synth_otomo} Palico ARC(s)",
                    plan.quality.max_dim()
                ));
            }
        } else {
            // mhol-core: also deploy Palico equipment extension runtime `otomo_gear.nro`
            // unless user already has standalone `zz-otomo-gear-runtime` installed!
            let existing_otomo = mods_dir
                .join("zz-otomo-gear-runtime/romfs/nativeNX/plugins/otomo_gear.nro")
                .is_file();
            let src_otomo = plugins_src.join("otomo_gear.nro");
            if !existing_otomo && src_otomo.is_file() {
                let dst_plugins = mod_native.join("plugins");
                fs::create_dir_all(&dst_plugins).map_err(|e| e.to_string())?;
                fs::copy(&src_otomo, dst_plugins.join("otomo_gear.nro"))
                    .map_err(|e| format!("copy otomo_gear.nro: {e}"))?;
                log(format!("      + {mod_id}: core plugin + otomo_gear.nro (Palico equipment runtime) ready"));
            } else {
                log(format!("      + {mod_id}: core plugin ready (reusing existing zz-otomo-gear-runtime)"));
            }
        }
    }

    if let Some(conv) = &plan.asset_converter {
        if conv.is_file() {
            log(format!("      Running external asset converter: {}", conv.display()));
            let q_arg = match plan.quality {
                TextureQuality::Hd => "hd",
                TextureQuality::Lite => "lite",
            };
            let status = Command::new(conv)
                .arg("--ol-client")
                .arg(&plan.ol_client_dir)
                .arg("--gu-mods")
                .arg(mods_dir)
                .arg("--recipes")
                .arg(&plan.recipes_dir)
                .arg("--quality")
                .arg(q_arg)
                .arg("--modules")
                .arg(modules.join(","))
                .status()
                .map_err(|e| format!("spawn converter {}: {e}", conv.display()))?;
            if !status.success() {
                return Err(format!("External asset converter exited with {status}"));
            }
        }
    }

    // 5. Update load_order.txt & write state marker
    log(if zh {
        "[5/5] 写入安全加载顺序 load_order.txt 与增量缓存状态...".into()
    } else {
        "[5/5] Updating load_order.txt and writing incremental cache state...".into()
    });
    let ordered = update_load_order(mods_dir, &modules, plan.mode == InstallMode::EnStandalone)?;
    let state = InstallState {
        project: "MHOL-pansion".into(),
        version: VERSION.into(),
        mode: format!("{:?}", plan.mode),
        quality: current_quality_str,
        modules: modules.clone(),
        ol_client: current_client_str,
    };
    let state_json = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())? + "\n";
    fs::write(mods_dir.join("mhol-core/.mhol-pansion-state.json"), state_json)
        .map_err(|e| format!("write state: {e}"))?;

    if plan.clean_rar_cache {
        if let Some(cache_dir) = &staged_rar.cache_dir_created {
            let _ = fs::remove_dir_all(cache_dir);
            log(if zh {
                format!("      已清理临时 .ifs 缓存目录: {}", cache_dir.display())
            } else {
                format!("      Cleaned temporary .ifs cache: {}", cache_dir.display())
            });
        }
    }

    log(if zh {
        format!(
            "\n安装完成！当前 load_order.txt 共 {} 项，已启用模块：{:?}",
            ordered.len(),
            modules
        )
    } else {
        format!(
            "\nInstallation complete! load_order.txt updated ({} entries). Installed: {:?}",
            ordered.len(),
            modules
        )
    });
    Ok(())
}

pub fn execute_install(plan: &InstallPlan) -> Result<(), String> {
    execute_install_with_log(plan, &mut |line| println!("{line}"))
}
