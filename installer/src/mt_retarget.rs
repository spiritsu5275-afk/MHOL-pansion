//! Native Rust MT Framework binary retargeting & zero-cache synthesizers:
//! 1. Zero-Asset Stage `m80d` (Dunes Night) builder directly from local MHGU `m01n`/`m01`.
//! 2. Zero-Cache Quest Synthesizer: builds all 9 Chapter 1 quests (`q16000101..q16000302` +
//!    loose `.ext`/`.qdl`/7-lang `.gmd`) directly from user's vanilla local MHGU romfs templates
//!    + `recipes/quests_spec.json` (zero Capcom assets redistributed!).
//! 3. Zero-Cache Monster ARC Synthesizer: converts CryEngine `.chr` + `.mtl` + `.dds` + `.png`
//!    + `.fsb` directly from the user's local MHOL client into Switch `ARC v17` (`MOD`, `MRL`,
//!    `TEX`, `LMT` pose, `hagi` carves `60xxx`, route templates, DSP-ADPCM audio) with HD/Lite sizing.
//! 4. Fast-path retargeters for enemy ARCs (`hagi`), quest ARCs (`REM`/EXT/QDL/GMD), and `m61d->m80d`.
use crate::cry_convert::{
    convert_chr_to_gu_mod, convert_fsb5_pcm_to_gu_bank, parse_mtl_diffuse_paths, png_to_switch_tex,
};
use crate::pak::ClientIndex;
use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::{
    arc::{self, Asset},
    lmt::{Track, Usage, Writer as LmtWriter},
    mrl,
    tex,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

pub const EXT: u32 = 0x1BBFD18E;
pub const LINK: u32 = 0x00E0BB1C;
pub const MESSAGE: u32 = 0x242BB29A;
pub const REM: u32 = 0x5B3C302D;
pub const HAGI: u32 = 0x33A84E14;
pub const BOSS: u32 = 0x2553701D;
pub const ZAKO: u32 = 0x32CA92F8;

const LANGS: &[&str] = &["chS", "chT", "eng", "fre", "ger", "ita", "spa"];

#[derive(Debug, Deserialize)]
pub struct IdRemap {
    pub quests: HashMap<String, u32>,
    pub items: HashMap<String, u16>,
}

impl IdRemap {
    pub fn load(recipes_dir: &Path) -> Result<Self> {
        let p = recipes_dir.join("id_remap.json");
        let raw = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn quest_map(&self) -> HashMap<u32, u32> {
        self.quests
            .iter()
            .filter_map(|(k, &v)| k.parse::<u32>().ok().map(|kk| (kk, v)))
            .collect()
    }

    pub fn item_map(&self) -> HashMap<u16, u16> {
        self.items
            .iter()
            .filter_map(|(k, &v)| k.parse::<u16>().ok().map(|kk| (kk, v)))
            .collect()
    }
}

#[derive(Debug, Deserialize)]
pub struct QuestsSpecFile {
    pub quests: Vec<QuestSpec>,
}

#[derive(Debug, Deserialize)]
pub struct QuestSpec {
    pub module: String,
    pub quest_id: u32,
    pub template_quest_id: u32,
    pub map_id: u8,
    pub quest_type: u8,
    pub star: u8,
    pub rank: u8,
    pub time_limit: u8,
    #[serde(default)]
    pub entry_req: Option<u8>,
    pub fee: u32,
    pub zenny: u32,
    #[serde(default)]
    pub points: Option<u32>,
    #[serde(default)]
    pub hrp: Option<u32>,
    #[serde(default)]
    pub supply_triggers: Vec<u8>,
    #[serde(default)]
    pub g_rank_tail: Vec<u8>,
    pub objective_bytes: Vec<u8>,
    pub boss_rows: Vec<Vec<u8>>,
    pub qdl_boss_slots: Vec<String>,
    pub qdl_rem_slots: Vec<String>,
    pub spawns: Vec<BossSpawnSpec>,
    pub custom_rems: Vec<RemPoolSpec>,
    pub messages: HashMap<String, QuestMessageSpec>,
}

#[derive(Debug, Deserialize)]
pub struct BossSpawnSpec {
    pub name: String,
    pub area: u8,
    pub yaw: f32,
    pub pos: [f32; 3],
}

#[derive(Debug, Deserialize)]
pub struct RemPoolSpec {
    pub name: String,
    pub flags: Vec<u8>,
    pub entries: Vec<[u16; 3]>,
}

#[derive(Debug, Deserialize)]
pub struct QuestMessageSpec {
    pub title: String,
    pub client: String,
    pub description: String,
    pub objective: String,
    pub sub_objective: String,
}

#[derive(Debug, Deserialize)]
pub struct MonstersSpecFile {
    pub monsters: Vec<MonsterSpec>,
}

#[derive(Debug, Deserialize)]
pub struct OtomoSpecFile {
    pub sets: Vec<OtomoSetSpec>,
}

#[derive(Debug, Deserialize)]
pub struct OtomoSetSpec {
    pub module: String,
    pub model_id: u16,
    pub donor_mid: u16,
    pub primary_hue: f32,
    pub accent_hue: f32,
    pub sat_mul: f32,
    pub val_mul: f32,
    pub dark_tint: [u8; 3],
    pub hi_tint: [u8; 3],
    pub blend: f32,
    pub hue_split: f32,
}

impl OtomoSpecFile {
    pub fn load(recipes_dir: &Path) -> Result<Self> {
        let p = recipes_dir.join("otomo_spec.json");
        let raw = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
        Ok(serde_json::from_str(&raw)?)
    }
}

#[derive(Debug, Deserialize)]
pub struct MonsterSpec {
    pub module: String,
    pub stem: String,
    pub chr_path: String,
    pub mtl_path: String,
    pub icon_key: String,
    pub icon_ol_candidates: Vec<String>,
    pub route_template_enemy: String,
    pub scale: f32,
    pub hagi_carves: Vec<[u16; 3]>,
}

impl QuestsSpecFile {
    pub fn load(recipes_dir: &Path) -> Result<Self> {
        let p = recipes_dir.join("quests_spec.json");
        let raw = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
        Ok(serde_json::from_str(&raw)?)
    }
}

impl MonstersSpecFile {
    pub fn load(recipes_dir: &Path) -> Result<Self> {
        let p = recipes_dir.join("monsters_spec.json");
        let raw = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
        Ok(serde_json::from_str(&raw)?)
    }
}

/// Equal-length ASCII byte pattern replacement inside MT Framework stage binaries.
fn replace_equal_bytes(buf: &mut [u8], from: &[u8], to: &[u8]) {
    assert_eq!(from.len(), to.len());
    if buf.len() < from.len() {
        return;
    }
    let mut i = 0;
    while i + from.len() <= buf.len() {
        if &buf[i..i + from.len()] == from {
            buf[i..i + to.len()].copy_from_slice(to);
            i += from.len();
        } else {
            i += 1;
        }
    }
}

fn rewrite_stage_arc(raw: &[u8], pairs: &[(&str, &str)]) -> Result<Vec<u8>> {
    let entries = arc::entries(raw)?;
    let mut assets = Vec::with_capacity(entries.len());
    for e in entries {
        let mut name = e.name.to_string();
        let mut data = e.unpack()?;
        for &(from, to) in pairs {
            name = name.replace(from, to);
            if from.len() == to.len() {
                replace_equal_bytes(&mut data, from.as_bytes(), to.as_bytes());
            }
        }
        assets.push(Asset {
            name,
            kind: e.kind,
            data,
        });
    }
    arc::encode(&assets)
}

/// Zero-Asset Stage Builder: synthesizes `mhol-maps` (`m91d` Dunes Night) directly from
/// the user's legitimate local MHGU `data/romfs/nativeNX/` (`m01n` / `m01`)!
pub fn build_m91_stage_from_gu_romfs(gu_romfs: &Path, mhol_maps_native: &Path) -> Result<usize> {
    let src_stage = gu_romfs.join("arc/stage/m01n");
    ensure!(
        src_stage.is_dir(),
        "GU native stage m01n not found at {}",
        src_stage.display()
    );

    let mut pairs_owned: Vec<(String, String)> = vec![
        ("m01n".into(), "m91d".into()),
        ("m01d".into(), "m91d".into()),
        ("m01_".into(), "m91_".into()),
    ];
    for a in 0..12 {
        pairs_owned.push((format!("m01a{a:02}n"), format!("m91a{a:02}d")));
        pairs_owned.push((format!("m01a{a:02}d"), format!("m91a{a:02}d")));
    }
    let pairs: Vec<(&str, &str)> = pairs_owned
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();

    let mut written = 0usize;
    let dst_stage = mhol_maps_native.join("arc/stage/m91d");
    fs::create_dir_all(&dst_stage)?;

    for ent in fs::read_dir(&src_stage)? {
        let ent = ent?;
        let p = ent.path();
        if !p.is_file() || p.extension().and_then(|s| s.to_str()) != Some("arc") {
            continue;
        }
        let fname = ent.file_name().to_string_lossy().to_string();
        let out_name = if fname.eq_ignore_ascii_case("m01n.arc") {
            "m91d.arc".to_string()
        } else {
            fname
        };
        let rewritten = rewrite_stage_arc(&fs::read(&p)?, &pairs)?;
        fs::write(dst_stage.join(out_name), rewritten)?;
        written += 1;
    }

    let src_com = gu_romfs.join("loc/arc/stage/map_com/m01.arc");
    if src_com.is_file() {
        let dst_com = mhol_maps_native.join("loc/arc/stage/map_com/m91.arc");
        fs::create_dir_all(dst_com.parent().unwrap())?;
        fs::write(&dst_com, rewrite_stage_arc(&fs::read(&src_com)?, &pairs)?)?;
        written += 1;
    }

    for &lang in LANGS {
        let lcom = gu_romfs.join(format!("{lang}/arc/stage/map_com/m01_{lang}.arc"));
        if lcom.is_file() {
            let dst = mhol_maps_native.join(format!("{lang}/arc/stage/map_com/m91_{lang}.arc"));
            fs::create_dir_all(dst.parent().unwrap())?;
            fs::write(&dst, rewrite_stage_arc(&fs::read(&lcom)?, &pairs)?)?;
            written += 1;
        }
        for src_ui_tag in ["m01n", "m01d"] {
            let ui_dir = gu_romfs.join(format!("{lang}/arc/stage/mapUI/{src_ui_tag}"));
            if !ui_dir.is_dir() {
                continue;
            }
            let dst_ui = mhol_maps_native.join(format!("{lang}/arc/stage/mapUI/m91d"));
            fs::create_dir_all(&dst_ui)?;
            for ent in fs::read_dir(&ui_dir)? {
                let ent = ent?;
                let p = ent.path();
                if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("arc") {
                    fs::write(
                        dst_ui.join(ent.file_name()),
                        rewrite_stage_arc(&fs::read(&p)?, &pairs)?,
                    )?;
                    written += 1;
                }
            }
            break;
        }
    }
    Ok(written)
}

/// Retarget an existing `m61d` stage folder to `m91d` (equal-length m61 -> m91).
pub fn retarget_m61_to_m91(src_native: &Path, mhol_maps_native: &Path) -> Result<usize> {
    let pairs = &[("m61d", "m91d"), ("m61a", "m91a"), ("m61_", "m91_")];
    let mut written = 0usize;

    let src_stage = src_native.join("arc/stage/m61d");
    if src_stage.is_dir() {
        let dst_stage = mhol_maps_native.join("arc/stage/m91d");
        fs::create_dir_all(&dst_stage)?;
        for ent in fs::read_dir(&src_stage)? {
            let ent = ent?;
            let p = ent.path();
            if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("arc") {
                let out_name = ent.file_name().to_string_lossy().replace("m61d", "m91d");
                fs::write(dst_stage.join(out_name), rewrite_stage_arc(&fs::read(&p)?, pairs)?)?;
                written += 1;
            }
        }
    }

    let src_com = src_native.join("loc/arc/stage/map_com/m61.arc");
    if src_com.is_file() {
        let dst = mhol_maps_native.join("loc/arc/stage/map_com/m91.arc");
        fs::create_dir_all(dst.parent().unwrap())?;
        fs::write(&dst, rewrite_stage_arc(&fs::read(&src_com)?, pairs)?)?;
        written += 1;
    }

    for &lang in LANGS {
        let lcom = src_native.join(format!("{lang}/arc/stage/map_com/m61_{lang}.arc"));
        if lcom.is_file() {
            let dst = mhol_maps_native.join(format!("{lang}/arc/stage/map_com/m91_{lang}.arc"));
            fs::create_dir_all(dst.parent().unwrap())?;
            fs::write(&dst, rewrite_stage_arc(&fs::read(&lcom)?, pairs)?)?;
            written += 1;
        }
        let ui_dir = src_native.join(format!("{lang}/arc/stage/mapUI/m61d"));
        if ui_dir.is_dir() {
            let dst_ui = mhol_maps_native.join(format!("{lang}/arc/stage/mapUI/m91d"));
            fs::create_dir_all(&dst_ui)?;
            for ent in fs::read_dir(&ui_dir)? {
                let ent = ent?;
                let p = ent.path();
                if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("arc") {
                    fs::write(
                        dst_ui.join(ent.file_name()),
                        rewrite_stage_arc(&fs::read(&p)?, pairs)?,
                    )?;
                    written += 1;
                }
            }
        }
    }
    Ok(written)
}

/// Helper: resolve a vanilla REM (`rem_xxxxxx`) or `z_m00d_000` entry from local GU romfs quest ARCs.
fn find_vanilla_quest_entry(gu_romfs: &Path, kind: u32, leaf: &str) -> Option<Vec<u8>> {
    for cand in [11345u32, 11408, 11425] {
        let p = gu_romfs.join(format!("loc/arc/quest/q{cand:07}.arc"));
        let Ok(raw) = fs::read(&p) else { continue };
        let Ok(ents) = arc::entries(&raw) else { continue };
        for e in ents {
            if e.kind == kind && e.name.rsplit('\\').next() == Some(leaf) {
                if let Ok(d) = e.unpack() {
                    return Some(d);
                }
            }
        }
    }
    None
}

/// Zero-Cache Quest Synthesizer: builds a complete Chapter 1 quest (`q{quest_id}.arc` +
/// loose `.ext`, `.qdl`, 7-language `.gmd`) directly from a vanilla GU quest ARC template!
///
/// CRITICAL GU INVARIANT: Both retail GU (`sub_3BA88C`) and `0-mhgu-sdk` (`load_local_quest_data`)
/// read `rQuestData` (`EXT`, `0x1BBFD18E`) from the VERY LAST entry (`list[count - 1]`) of `q*.arc`!
/// Entries MUST therefore be emitted in canonical GU order with `EXT` strictly LAST.
pub fn synthesize_quest_from_gu_template(
    gu_romfs: &Path,
    spec: &QuestSpec,
    dst_native: &Path,
) -> Result<usize> {
    let tpl_path = gu_romfs.join(format!("loc/arc/quest/q{:07}.arc", spec.template_quest_id));
    ensure!(
        tpl_path.is_file(),
        "Vanilla GU quest template not found: {}",
        tpl_path.display()
    );
    let tpl_raw = fs::read(&tpl_path)?;
    let entries = arc::entries(&tpl_raw)?;
    let old_s = format!("{:07}", spec.template_quest_id);
    let new_s = spec.quest_id.to_string();

    // Locate template REM (184B), template BOSS spawn block (32B), and empty ZAKO (`z_m00d_000`)
    let rem_template = entries
        .iter()
        .find(|e| e.kind == REM)
        .map(|e| e.unpack())
        .transpose()?
        .unwrap_or_else(|| {
            let mut d = vec![0u8; 184];
            d[0..4].copy_from_slice(&1.0f32.to_le_bytes());
            d[4..8].copy_from_slice(&1u32.to_le_bytes());
            d
        });
    let boss_template = entries
        .iter()
        .find(|e| e.kind == BOSS)
        .map(|e| e.unpack())
        .transpose()?
        .unwrap_or_else(|| vec![0u8; 32]);
    let mut tpl_rems: HashMap<String, Vec<u8>> = HashMap::new();
    let mut zako_empty: Option<Vec<u8>> = None;
    for e in &entries {
        if e.kind == REM {
            if let Some(leaf) = e.name.rsplit('\\').next() {
                if let Ok(d) = e.unpack() {
                    tpl_rems.insert(leaf.to_string(), d);
                }
            }
        } else if e.kind == ZAKO && e.name.rsplit('\\').next() == Some("z_m00d_000") {
            if let Ok(d) = e.unpack() {
                zako_empty = Some(d);
            }
        }
    }
    if zako_empty.is_none() {
        zako_empty = find_vanilla_quest_entry(gu_romfs, ZAKO, "z_m00d_000");
    }

    let mut rem_count = 0usize;
    let mut other_assets: Vec<Asset> = Vec::new();
    let mut link_asset: Option<Asset> = None;
    let mut msg_assets: Vec<Asset> = Vec::new();
    let mut ext_asset: Option<Asset> = None;

    for e in entries {
        // BOSS, ZAKO, and REM are emitted explicitly in canonical order below
        if matches!(e.kind, BOSS | ZAKO | REM) {
            continue;
        }
        let mut name = e.name.replace(&old_s, &new_s);
        let mut data = e.unpack()?;

        match e.kind {
            EXT => {
                ensure!(data.len() >= 369, "unexpected EXT size {}", data.len());
                data[12..16].copy_from_slice(&spec.quest_id.to_le_bytes());
                data[16] = spec.quest_type;
                data[18] = spec.star;
                data[19] = spec.rank;
                data[20] = spec.map_id;
                data[21] = 0; // clear vanilla template unk21 flag (e.g. q0011345)
                data[22] = if spec.time_limit > 0 { spec.time_limit } else { 50 };
                if let Some(req) = spec.entry_req {
                    data[26] = req;
                }
                if spec.objective_bytes.len() == 17 {
                    data[29..46].copy_from_slice(&spec.objective_bytes);
                }
                // Exact MHGU EXT payout & HR offsets (verified against frontier_quest.py & all 9 working quests)
                data[49..53].copy_from_slice(&spec.fee.to_le_bytes());
                data[53..57].fill(0);
                data[57..61].copy_from_slice(&spec.zenny.to_le_bytes());
                data[61..65].fill(0); // sub_zenny = 0 (no subquest)
                if let Some(pts) = spec.points {
                    data[65..69].copy_from_slice(&pts.to_le_bytes());
                }
                data[73..77].fill(0); // sub_points = 0
                if let Some(hrp) = spec.hrp {
                    data[77..81].copy_from_slice(&hrp.to_le_bytes());
                }
                data[81..85].fill(0); // sub_hrp = 0
                if spec.supply_triggers.len() == 12 {
                    data[88..100].copy_from_slice(&spec.supply_triggers);
                } else {
                    data[88..90].fill(0);
                }
                // Clear both boss rows first, then populate spec rows
                data[100..126].fill(0);
                for (idx, row) in spec.boss_rows.iter().enumerate().take(2) {
                    if row.len() == 13 {
                        let start = 100 + idx * 13;
                        data[start..start + 13].copy_from_slice(row);
                    }
                }
                if spec.g_rank_tail.len() == 3 {
                    data[165..168].copy_from_slice(&spec.g_rank_tail);
                }
                // Clear legacy u8 monster icon slots so MHGU-DE 196..244 atlas is untouched
                data[214..219].fill(0);
                // Rewrite the 7 embedded GMD references (223..363, stride 20: u32 tag + 16B ascii)
                for i in 0..7 {
                    let off = 223 + i * 20;
                    let key_slice = &data[off + 4..off + 20];
                    let end = key_slice.iter().position(|&b| b == 0).unwrap_or(16);
                    if let Ok(key_str) = std::str::from_utf8(&key_slice[..end]) {
                        let replaced = key_str.replace(&old_s, &new_s);
                        let mut padded = [0u8; 16];
                        let n = replaced.len().min(16);
                        padded[..n].copy_from_slice(&replaced.as_bytes()[..n]);
                        data[off + 4..off + 20].copy_from_slice(&padded);
                    }
                }
                data[368] = 0; // clear vanilla template tail flag (e.g. q0011345=3, q0011425=4)

                let out_ext = dst_native.join(format!("{}.ext", name.replace('\\', "/")));
                fs::create_dir_all(out_ext.parent().unwrap())?;
                fs::write(&out_ext, &data)?;
                ext_asset = Some(Asset { name, kind: EXT, data });
            }
            LINK => {
                ensure!(data.len() >= 8 && (data.len() - 8) % 20 == 0, "unexpected QDL");
                let mut qdl = data[..8].to_vec();
                let count = (data.len() - 8) / 20;
                for i in 0..count {
                    let row = &data[8 + 20 * i..8 + 20 * (i + 1)];
                    qdl.extend_from_slice(&row[..4]);
                    let end = row[4..20].iter().position(|&b| b == 0).unwrap_or(16);
                    let mut entry_name = std::str::from_utf8(&row[4..4 + end])?
                        .replace(&old_s, &new_s);
                    if i < spec.qdl_boss_slots.len() {
                        entry_name = spec.qdl_boss_slots[i].clone();
                    } else if (5..8).contains(&i) {
                        // All Chapter 1 quests use empty zako set `z_m00d_000` (never leak template map zako)
                        entry_name = "z_m00d_000".to_string();
                    } else if (8..13).contains(&i) && (i - 8) < spec.qdl_rem_slots.len() {
                        entry_name = spec.qdl_rem_slots[i - 8].clone();
                    }
                    let mut padded = [0u8; 16];
                    let n = entry_name.len().min(16);
                    padded[..n].copy_from_slice(&entry_name.as_bytes()[..n]);
                    qdl.extend_from_slice(&padded);
                }
                data = qdl;
                let out_qdl = dst_native.join(format!("{}.qdl", name.replace('\\', "/")));
                fs::create_dir_all(out_qdl.parent().unwrap())?;
                fs::write(&out_qdl, &data)?;
                link_asset = Some(Asset { name, kind: LINK, data });
            }
            MESSAGE => {
                let lang = name.split('\\').next().unwrap_or("eng");
                let label_len = u32::from_le_bytes(data[36..40].try_into()?) as usize;
                let start = 41 + label_len;
                let old_label = std::str::from_utf8(&data[40..40 + label_len])?;
                let new_label = old_label.replace(&old_s, &new_s);
                let orig_body = std::str::from_utf8(&data[start..])?;
                let mut fields: Vec<String> = orig_body.split('\0').take(7).map(String::from).collect();
                while fields.len() < 7 {
                    fields.push(String::new());
                }
                if let Some(m) = spec.messages.get(lang).or_else(|| spec.messages.get("eng")) {
                    fields[0] = m.title.clone();
                    fields[1] = m.client.clone();
                    fields[2] = m.description.clone();
                    fields[4] = m.objective.clone();
                    fields[6] = m.sub_objective.clone();
                }
                let mut payload = Vec::new();
                for f in &fields {
                    payload.extend_from_slice(f.as_bytes());
                    payload.push(0);
                }
                let mut rebuilt = data[..40].to_vec();
                rebuilt[32..36].copy_from_slice(&(payload.len() as u32).to_le_bytes());
                rebuilt[36..40].copy_from_slice(&(new_label.len() as u32).to_le_bytes());
                rebuilt.extend_from_slice(new_label.as_bytes());
                rebuilt.push(0);
                rebuilt.extend_from_slice(&payload);
                data = rebuilt;

                let out_gmd = dst_native.join(format!("{}.gmd", name.replace('\\', "/")));
                fs::create_dir_all(out_gmd.parent().unwrap())?;
                fs::write(&out_gmd, &data)?;
                msg_assets.push(Asset { name, kind: MESSAGE, data });
            }
            _ => {
                name = name.replace("m61", "m91");
                other_assets.push(Asset { name, kind: e.kind, data });
            }
        }
    }

    // Assemble ARC in STRICT canonical MHGU order:
    //   1. BOSS  2. ZAKO (`z_m00d_000`)  3. REM (all referenced slots)  4. SUPP/PLUS
    //   5. LINK (`questLink_...`)  6. MESSAGE (7 langs)  7. EXT (`questData_...` — MUST BE LAST!)
    let mut assets: Vec<Asset> = Vec::with_capacity(24);

    // 1. BOSS spawn blocks
    for sp in &spec.spawns {
        let mut blk = if boss_template.len() >= 32 {
            boss_template.clone()
        } else {
            vec![0u8; 32]
        };
        blk[12] = sp.area;
        blk[16..20].copy_from_slice(&sp.yaw.to_le_bytes());
        blk[20..24].copy_from_slice(&sp.pos[0].to_le_bytes());
        blk[24..28].copy_from_slice(&sp.pos[1].to_le_bytes());
        blk[28..32].copy_from_slice(&sp.pos[2].to_le_bytes());
        assets.push(Asset {
            name: format!("quest\\boss\\setEmMain\\{}", sp.name),
            kind: BOSS,
            data: blk,
        });
    }

    // 2. ZAKO (`z_m00d_000`)
    if let Some(zdata) = zako_empty {
        assets.push(Asset {
            name: "quest\\zako\\emSetList\\z_m00d_000".to_string(),
            kind: ZAKO,
            data: zdata,
        });
    }

    // 3. REM pools: emit every unique REM referenced in `qdl_rem_slots` (plus any custom_rems)
    let mut emitted_rems: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let custom_rem_map: HashMap<&str, &RemPoolSpec> = spec
        .custom_rems
        .iter()
        .map(|r| (r.name.as_str(), r))
        .collect();
    let build_custom_rem = |r: &RemPoolSpec, rem_count: &mut usize| -> Vec<u8> {
        let mut blk = vec![0u8; 184];
        let hdr_copy = rem_template.len().min(24);
        blk[..hdr_copy].copy_from_slice(&rem_template[..hdr_copy]);
        if r.flags.len() == 4 {
            blk[8..12].copy_from_slice(&r.flags);
        }
        let mut off = 24usize;
        for &[iid, qty, weight] in &r.entries {
            if off + 4 > blk.len() {
                break;
            }
            blk[off..off + 2].copy_from_slice(&iid.to_le_bytes());
            blk[off + 2] = qty as u8;
            blk[off + 3] = weight as u8;
            off += 4;
            if iid >= 60000 {
                *rem_count += 1;
            }
        }
        blk
    };
    let make_empty_rem = || -> Vec<u8> {
        let mut blk = vec![0u8; 184];
        blk[0..4].copy_from_slice(&1.0f32.to_le_bytes());
        blk[4..8].copy_from_slice(&1u32.to_le_bytes());
        blk
    };

    for slot_name in &spec.qdl_rem_slots {
        if slot_name.is_empty() || !emitted_rems.insert(slot_name.clone()) {
            continue;
        }
        let data = if let Some(r) = custom_rem_map.get(slot_name.as_str()) {
            build_custom_rem(r, &mut rem_count)
        } else if let Some(d) = tpl_rems.get(slot_name) {
            d.clone()
        } else if let Some(d) = find_vanilla_quest_entry(gu_romfs, REM, slot_name) {
            d
        } else {
            make_empty_rem()
        };
        assets.push(Asset {
            name: format!("quest\\rem\\{slot_name}"),
            kind: REM,
            data,
        });
    }
    for r in &spec.custom_rems {
        if emitted_rems.insert(r.name.clone()) {
            let data = build_custom_rem(r, &mut rem_count);
            assets.push(Asset {
                name: format!("quest\\rem\\{}", r.name),
                kind: REM,
                data,
            });
        }
    }

    // 4. SUPP & PLUS
    assets.extend(other_assets);
    // 5. QDL LINK
    if let Some(link) = link_asset {
        assets.push(link);
    }
    // 6. 7-Language GMD MESSAGES
    assets.extend(msg_assets);
    // 7. EXT (`rQuestData`) — MUST BE THE VERY LAST ENTRY IN `q*.arc`!
    let ext = ext_asset.context("template quest ARC missing EXT entry")?;
    assets.push(ext);
    ensure!(
        assets.last().is_some_and(|a| a.kind == EXT),
        "internal invariant violated: EXT must be the final entry in q*.arc"
    );

    let q_arc_path = dst_native.join(format!("loc/arc/quest/q{}.arc", spec.quest_id));
    fs::create_dir_all(q_arc_path.parent().unwrap())?;
    fs::write(&q_arc_path, arc::encode(&assets)?)?;
    Ok(rem_count)
}

/// Build a GU `hagi` carve table (0x33a84e14) directly from remapped `[item_id, qty, weight]` rows.
pub fn build_hagi_bytes(carves: &[[u16; 3]]) -> Vec<u8> {
    let mut d = vec![0u8; 26 + 80 * 4];
    d[0..4].copy_from_slice(&1.0f32.to_le_bytes());
    d[4] = 9;
    d[5] = 0;
    for b in &mut d[6..26] {
        *b = 255;
    }
    for j in 0..80 {
        let o = 26 + j * 4;
        d[o] = 255;
        d[o + 1] = 255;
    }
    for (j, &[iid, qty, weight]) in carves.iter().enumerate().take(80) {
        let o = 26 + j * 4;
        d[o] = weight as u8;
        d[o + 1] = qty as u8;
        d[o + 2..o + 4].copy_from_slice(&iid.to_le_bytes());
    }
    d
}

/// Zero-Cache Monster ARC Synthesizer: converts a monster `.chr` + `.mtl` + `.dds` + `.png` + `.fsb`
/// directly from the user's legitimate local MHOL client into a valid Switch `ARC v17`, merging
/// native GU material shader & route templates from local `data/romfs/nativeNX/`!
pub fn synthesize_monster_from_client(
    idx: &ClientIndex,
    gu_romfs: Option<&Path>,
    spec: &MonsterSpec,
    max_dim: u32,
    dst_native: &Path,
) -> Result<bool> {
    let Ok(chr_bytes) = idx.read_bytes(&spec.chr_path) else {
        return Ok(false);
    };
    let Ok(converted) = convert_chr_to_gu_mod(&chr_bytes, spec.scale * 100.0, &spec.stem) else {
        return Ok(false);
    };

    let em_family = &spec.stem[..5]; // e.g. "em113", "em149", "em151"
    let dir = format!("enemy\\{em_family}\\{}", spec.stem);
    let mdl = format!("{dir}\\mod\\{}", spec.stem);
    let mut assets: Vec<Asset> = Vec::new();

    // 1. Minimal non-looping bind-pose LMT v67 (valid GU skeleton pose fallback)
    let mut lmt = LmtWriter::new(1)?;
    let zero_root = Track {
        bone: 255,
        usage: Usage::RootTranslation,
        samples: vec![glam::Vec4::ZERO; 2],
    };
    lmt.clip(0, 2, &[zero_root])?;
    assets.push(Asset {
        name: format!("{dir}\\mot\\{}_pose", spec.stem),
        kind: arc::MOTION,
        data: lmt.finish(),
    });

    // 2. Textures from .mtl XML or directory DDS scan -> Switch TEX (HD or Lite)
    let mut dds_paths = Vec::new();
    if let Ok(mtl_bytes) = idx.read_bytes(&spec.mtl_path) {
        if let Ok(mtl_str) = std::str::from_utf8(&mtl_bytes) {
            dds_paths = parse_mtl_diffuse_paths(mtl_str);
        }
    }
    if dds_paths.is_empty() {
        let chr_dir = spec
            .chr_path
            .rsplit_once('/')
            .map(|(d, _)| format!("{d}/"))
            .unwrap_or_default();
        dds_paths = idx.list_matching(&chr_dir, ".dds");
    }

    let mut tex_names = Vec::new();
    for (j, dpath) in dds_paths.iter().take(spec.stem.len().max(8)).enumerate() {
        if let Ok(dds_raw) = idx.read_bytes(dpath) {
            if let Ok(tex_data) = dds_to_switch_tex(&dds_raw, max_dim, true) {
                let key = format!("{dir}\\tex\\{}_{j}", spec.stem);
                tex_names.push(key.clone());
                assets.push(Asset {
                    name: key,
                    kind: arc::TEXTURE,
                    data: tex_data,
                });
            }
        }
    }
    // Always guarantee at least 1 albedo + 1 specular texture for valid MRL binding
    if tex_names.is_empty() {
        let key = format!("{dir}\\tex\\{}_0", spec.stem);
        tex_names.push(key.clone());
        assets.push(Asset {
            name: key,
            kind: arc::TEXTURE,
            data: tex::rgba8(4, 4, &[160u8, 160, 160, 255].repeat(16))?,
        });
    }
    let spec_key = format!("{dir}\\tex\\{}_sp", spec.stem);
    let spec_idx = tex_names.len();
    tex_names.push(spec_key.clone());
    assets.push(Asset {
        name: spec_key,
        kind: arc::TEXTURE,
        data: tex::rgba8(4, 4, &[16u8, 16, 16, 255].repeat(16))?,
    });

    // 3. MRL from local GU weapon/enemy material template (if romfs available)
    if let Some(romfs) = gu_romfs {
        let w00 = romfs.join("arc/weapon/w00/005.arc");
        if w00.is_file() {
            if let Ok(src) = fs::read(&w00) {
                if let Ok(ents) = arc::entries(&src) {
                    if let Some(tpl_ent) = ents.into_iter().find(|e| e.kind == arc::MATERIAL) {
                        if let Ok(tpl) = tpl_ent.unpack() {
                            let mats: Vec<mrl::Material> = (0..converted.material_slots)
                                .map(|i| mrl::Material {
                                    name: format!("{}_mat{i}", spec.stem),
                                    albedo: i % spec_idx,
                                    cutout: false,
                                })
                                .collect();
                            if let Ok(mut mat_bytes) =
                                mrl::encode_skin(&tpl, &tex_names, &mats, spec_idx, &BTreeMap::new(), None)
                            {
                                let _ = mrl::show_backfaces(&mut mat_bytes);
                                assets.push(Asset {
                                    name: mdl.clone(),
                                    kind: arc::MATERIAL,
                                    data: mat_bytes,
                                });
                            }
                        }
                    }
                }
            }
        }
        // Merge vanilla GU area navigation tables (area_link / area_select / map_info / area_eat)
        let route_arc = romfs.join(format!("arc/enemy/{}.arc", spec.route_template_enemy));
        if route_arc.is_file() {
            if let Ok(raw) = fs::read(&route_arc) {
                if let Ok(ents) = arc::entries(&raw) {
                    for e in ents {
                        let parts: Vec<&str> = e.name.split('\\').collect();
                        if parts.get(1).is_some_and(|s| {
                            matches!(*s, "area_link" | "area_select" | "map_info" | "area_eat")
                        }) {
                            if let Ok(d) = e.unpack() {
                                assets.push(Asset {
                                    name: e.name.replace(&spec.route_template_enemy, &spec.stem),
                                    kind: e.kind,
                                    data: d,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. Skinned MOD 0xD4
    assets.push(Asset {
        name: mdl,
        kind: arc::MODEL,
        data: converted.mod_bytes,
    });

    // 5. Remapped HAGI carve table (60xxx)
    if !spec.hagi_carves.is_empty() {
        assets.push(Asset {
            name: format!("{dir}\\data\\{}_hagi", spec.stem),
            kind: HAGI,
            data: build_hagi_bytes(&spec.hagi_carves),
        });
    }

    // 6. Optional FSB5 PCM audio bank conversion (pure-Rust DSP-ADPCM)
    let chr_dir = spec
        .chr_path
        .rsplit_once('/')
        .map(|(d, _)| format!("{d}/"))
        .unwrap_or_default();
    for fsb_path in idx.list_matching(&chr_dir, ".fsb").into_iter().take(1) {
        if let Ok(fsb_raw) = idx.read_bytes(&fsb_path) {
            let bank = format!("sound\\se\\em\\{}\\snd_{}", spec.stem, spec.stem);
            if let Ok(snd_assets) = convert_fsb5_pcm_to_gu_bank(&fsb_raw, &bank) {
                assets.extend(snd_assets);
            }
        }
    }

    let out_arc = dst_native.join(format!("arc/enemy/{}.arc", spec.stem));
    fs::create_dir_all(out_arc.parent().unwrap())?;
    fs::write(&out_arc, arc::encode(&assets)?)?;

    // 7. Convert PNG monster icon if present in MHOL client
    for cand in &spec.icon_ol_candidates {
        if let Ok(png_bytes) = idx.read_bytes(cand) {
            if let Ok(tex_bytes) = png_to_switch_tex(&png_bytes) {
                let dst_icon = dst_native.join(&spec.icon_key);
                fs::create_dir_all(dst_icon.parent().unwrap())?;
                fs::write(&dst_icon, tex_bytes)?;
                break;
            }
        }
    }

    Ok(true)
}

/// Remap item IDs inside a GU `hagi` carve table (0x33a84e14): 80 entries of `(weight: u8, qty: u8, item_id: u16)` starting at offset 26.
pub fn remap_hagi_bytes(data: &mut [u8], item_map: &HashMap<u16, u16>) -> usize {
    let mut changed = 0usize;
    let mut off = 26usize;
    while off + 4 <= data.len() {
        let id = u16::from_le_bytes([data[off + 2], data[off + 3]]);
        if let Some(&new_id) = item_map.get(&id) {
            data[off + 2..off + 4].copy_from_slice(&new_id.to_le_bytes());
            changed += 1;
        }
        off += 4;
    }
    changed
}

/// Remap item IDs inside a GU `REM` quest reward table (0x5b3c302d): entries of `(item_id: u16, qty: u8, weight: u8)` starting at offset 24.
pub fn remap_rem_bytes(data: &mut [u8], item_map: &HashMap<u16, u16>) -> usize {
    let mut changed = 0usize;
    let mut off = 24usize;
    while off + 4 <= data.len() {
        let id = u16::from_le_bytes([data[off], data[off + 1]]);
        if let Some(&new_id) = item_map.get(&id) {
            data[off..off + 2].copy_from_slice(&new_id.to_le_bytes());
            changed += 1;
        }
        off += 4;
    }
    changed
}

/// Retarget an enemy ARC (`em113_*.arc`, `em149_*.arc`, `em151_02.arc`), remapping all embedded `hagi` carve IDs.
pub fn retarget_enemy_arc(raw: &[u8], item_map: &HashMap<u16, u16>) -> Result<(Vec<u8>, usize)> {
    let entries = arc::entries(raw)?;
    let mut assets = Vec::with_capacity(entries.len());
    let mut total_remapped = 0usize;
    for e in entries {
        let mut data = e.unpack()?;
        if e.kind == HAGI {
            total_remapped += remap_hagi_bytes(&mut data, item_map);
        }
        assets.push(Asset {
            name: e.name.to_string(),
            kind: e.kind,
            data,
        });
    }
    Ok((arc::encode(&assets)?, total_remapped))
}

fn patch_qdl_bytes(orig: &[u8], old_q: &str, new_q: &str) -> Result<Vec<u8>> {
    ensure!(orig.len() >= 8 && (orig.len() - 8) % 20 == 0, "unexpected QDL size");
    let mut out = orig[..8].to_vec();
    let count = (orig.len() - 8) / 20;
    for i in 0..count {
        let row = &orig[8 + 20 * i..8 + 20 * (i + 1)];
        out.extend_from_slice(&row[..4]);
        let end = row[4..20].iter().position(|&b| b == 0).unwrap_or(16);
        let name = std::str::from_utf8(&row[4..4 + end])?.replace(old_q, new_q);
        ensure!(name.len() <= 16, "QDL entry too long: {name}");
        let mut padded = [0u8; 16];
        padded[..name.len()].copy_from_slice(name.as_bytes());
        out.extend_from_slice(&padded);
    }
    Ok(out)
}

fn patch_gmd_label(orig: &[u8], old_q: &str, new_q: &str) -> Result<Vec<u8>> {
    ensure!(orig.len() >= 41, "short GMD");
    let payload_len = u32::from_le_bytes(orig[32..36].try_into()?) as usize;
    let label_len = u32::from_le_bytes(orig[36..40].try_into()?) as usize;
    let start = 41 + label_len;
    ensure!(orig.len() == start + payload_len, "unexpected GMD layout");
    let old_label = std::str::from_utf8(&orig[40..40 + label_len])?;
    let new_label = old_label.replace(old_q, new_q);
    let payload = &orig[start..];

    let mut out = orig[..40].to_vec();
    out[32..36].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    out[36..40].copy_from_slice(&(new_label.len() as u32).to_le_bytes());
    out.extend_from_slice(new_label.as_bytes());
    out.push(0);
    out.extend_from_slice(payload);
    Ok(out)
}

/// Retarget a full quest bundle (`q{old_q}.arc` + loose `.ext`/`.qdl`/7x`.gmd`) into `q{new_q}`.
pub fn retarget_quest_arc(
    raw_quest_arc: &[u8],
    old_q: u32,
    new_q: u32,
    item_map: &HashMap<u16, u16>,
    dst_native: &Path,
) -> Result<usize> {
    let old_s = old_q.to_string();
    let new_s = new_q.to_string();
    ensure!(old_s.len() == new_s.len(), "quest IDs must be 8 digits");

    let entries = arc::entries(raw_quest_arc)?;
    let mut assets = Vec::with_capacity(entries.len());
    let mut remapped_items = 0usize;

    for e in entries {
        let name = e.name.replace(&old_s, &new_s);
        let mut data = e.unpack()?;

        match e.kind {
            EXT => {
                replace_equal_bytes(&mut data, old_s.as_bytes(), new_s.as_bytes());
                if data.len() >= 16 {
                    data[12..16].copy_from_slice(&new_q.to_le_bytes());
                }
                if data.len() > 20 && data[20] == 61 {
                    data[20] = 91;
                }
                if data.len() >= 219 {
                    for b in &mut data[214..219] {
                        *b = 0;
                    }
                }
                let out_ext = dst_native.join(format!("{}.ext", name.replace('\\', "/")));
                fs::create_dir_all(out_ext.parent().unwrap())?;
                fs::write(&out_ext, &data)?;
            }
            LINK => {
                data = patch_qdl_bytes(&data, &old_s, &new_s)?;
                let out_qdl = dst_native.join(format!("{}.qdl", name.replace('\\', "/")));
                fs::create_dir_all(out_qdl.parent().unwrap())?;
                fs::write(&out_qdl, &data)?;
            }
            MESSAGE => {
                data = patch_gmd_label(&data, &old_s, &new_s)?;
                let out_gmd = dst_native.join(format!("{}.gmd", name.replace('\\', "/")));
                fs::create_dir_all(out_gmd.parent().unwrap())?;
                fs::write(&out_gmd, &data)?;
            }
            REM => {
                remapped_items += remap_rem_bytes(&mut data, item_map);
            }
            _ => {}
        }

        assets.push(Asset {
            name,
            kind: e.kind,
            data,
        });
    }

    let q_arc_path = dst_native.join(format!("loc/arc/quest/q{new_q}.arc"));
    fs::create_dir_all(q_arc_path.parent().unwrap())?;
    fs::write(&q_arc_path, arc::encode(&assets)?)?;
    Ok(remapped_items)
}

fn unpack_rgb565(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u8;
    let g = ((c >> 5) & 63) as u8;
    let b = (c & 31) as u8;
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// Pure-Rust DDS decoder (DXT1 / DXT3 / DXT5 / uncompressed RGBA8) -> RGBA8 pixels.
pub fn decode_dds_rgba8(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    ensure!(bytes.len() >= 128 && &bytes[..4] == b"DDS ", "invalid DDS header");
    let h = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
    let w = u32::from_le_bytes(bytes[16..20].try_into()?) as usize;
    let pf_flags = u32::from_le_bytes(bytes[80..84].try_into()?);
    let fourcc = &bytes[84..88];
    let data = &bytes[128..];
    let mut rgba = vec![0u8; w * h * 4];

    if (pf_flags & 0x4) == 0 {
        let bits_pp = u32::from_le_bytes(bytes[88..92].try_into()?);
        let rmask = u32::from_le_bytes(bytes[92..96].try_into()?);
        let is_bgr = rmask == 0x00ff_0000;
        match bits_pp {
            32 => {
                ensure!(data.len() >= w * h * 4, "truncated 32-bit DDS");
                for (dest, src) in rgba.chunks_exact_mut(4).zip(data.chunks_exact(4)) {
                    if is_bgr {
                        dest.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
                    } else {
                        dest.copy_from_slice(src);
                    }
                }
            }
            24 => {
                ensure!(data.len() >= w * h * 3, "truncated 24-bit DDS");
                for (dest, src) in rgba.chunks_exact_mut(4).zip(data.chunks_exact(3)) {
                    if is_bgr {
                        dest.copy_from_slice(&[src[2], src[1], src[0], 255]);
                    } else {
                        dest.copy_from_slice(&[src[0], src[1], src[2], 255]);
                    }
                }
            }
            16 => {
                ensure!(data.len() >= w * h * 2, "truncated 16-bit DDS");
                for (dest, src) in rgba.chunks_exact_mut(4).zip(data.chunks_exact(2)) {
                    dest.copy_from_slice(&[src[0], src[0], src[0], src[1]]);
                }
            }
            8 => {
                ensure!(data.len() >= w * h, "truncated 8-bit DDS");
                let amask = u32::from_le_bytes(bytes[104..108].try_into()?);
                let is_alpha = pf_flags == 2 || amask == 0xff;
                for (dest, &v) in rgba.chunks_exact_mut(4).zip(data.iter()) {
                    if is_alpha {
                        dest.copy_from_slice(&[255, 255, 255, v]);
                    } else {
                        dest.copy_from_slice(&[v, v, v, v]);
                    }
                }
            }
            other => bail!("unsupported uncompressed DDS bit depth {other}"),
        }
        return Ok((w as u32, h as u32, rgba));
    }

    let bx_cnt = w.div_ceil(4);
    let by_cnt = h.div_ceil(4);
    match fourcc {
        b"DXT1" => {
            for by in 0..by_cnt {
                for bx in 0..bx_cnt {
                    let off = (by * bx_cnt + bx) * 8;
                    if off + 8 > data.len() { break; }
                    let c0 = u16::from_le_bytes(data[off..off + 2].try_into()?);
                    let c1 = u16::from_le_bytes(data[off + 2..off + 4].try_into()?);
                    let bits = u32::from_le_bytes(data[off + 4..off + 8].try_into()?);
                    let p0 = unpack_rgb565(c0);
                    let p1 = unpack_rgb565(c1);
                    let mut pal = [[0u8; 4]; 4];
                    pal[0] = [p0[0], p0[1], p0[2], 255];
                    pal[1] = [p1[0], p1[1], p1[2], 255];
                    if c0 > c1 {
                        for k in 0..3 {
                            pal[2][k] = ((2 * p0[k] as u16 + p1[k] as u16 + 1) / 3) as u8;
                            pal[3][k] = ((p0[k] as u16 + 2 * p1[k] as u16 + 1) / 3) as u8;
                        }
                        pal[2][3] = 255;
                        pal[3][3] = 255;
                    } else {
                        for k in 0..3 {
                            pal[2][k] = ((p0[k] as u16 + p1[k] as u16) / 2) as u8;
                        }
                        pal[2][3] = 255;
                    }
                    for py in 0..4 {
                        let y = by * 4 + py;
                        if y >= h { continue; }
                        for px in 0..4 {
                            let x = bx * 4 + px;
                            if x >= w { continue; }
                            let idx = ((bits >> (2 * (py * 4 + px))) & 3) as usize;
                            rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&pal[idx]);
                        }
                    }
                }
            }
        }
        b"DXT3" | b"DXT5" => {
            let is_dxt5 = fourcc == b"DXT5";
            for by in 0..by_cnt {
                for bx in 0..bx_cnt {
                    let off = (by * bx_cnt + bx) * 16;
                    if off + 16 > data.len() { break; }
                    let mut apal = [0u8; 8];
                    let mut abits: u64 = 0;
                    if is_dxt5 {
                        let (a0, a1) = (data[off], data[off + 1]);
                        apal[0] = a0;
                        apal[1] = a1;
                        if a0 > a1 {
                            for i in 1..=6 {
                                apal[i + 1] = (((7 - i) as u16 * a0 as u16 + i as u16 * a1 as u16 + 3) / 7) as u8;
                            }
                        } else {
                            for i in 1..=4 {
                                apal[i + 1] = (((5 - i) as u16 * a0 as u16 + i as u16 * a1 as u16 + 2) / 5) as u8;
                            }
                            apal[6] = 0;
                            apal[7] = 255;
                        }
                        for i in 0..6 {
                            abits |= (data[off + 2 + i] as u64) << (8 * i);
                        }
                    }
                    let c0 = u16::from_le_bytes(data[off + 8..off + 10].try_into()?);
                    let c1 = u16::from_le_bytes(data[off + 10..off + 12].try_into()?);
                    let bits = u32::from_le_bytes(data[off + 12..off + 16].try_into()?);
                    let p0 = unpack_rgb565(c0);
                    let p1 = unpack_rgb565(c1);
                    let mut pal = [[0u8; 3]; 4];
                    pal[0] = p0;
                    pal[1] = p1;
                    for k in 0..3 {
                        pal[2][k] = ((2 * p0[k] as u16 + p1[k] as u16 + 1) / 3) as u8;
                        pal[3][k] = ((p0[k] as u16 + 2 * p1[k] as u16 + 1) / 3) as u8;
                    }
                    for py in 0..4 {
                        let y = by * 4 + py;
                        if y >= h { continue; }
                        for px in 0..4 {
                            let x = bx * 4 + px;
                            if x >= w { continue; }
                            let pi = py * 4 + px;
                            let rgb = pal[((bits >> (2 * pi)) & 3) as usize];
                            let a = if is_dxt5 {
                                apal[((abits >> (3 * pi)) & 7) as usize]
                            } else {
                                let nibble = (data[off + pi / 2] >> (4 * (pi % 2))) & 0xF;
                                nibble | (nibble << 4)
                            };
                            rgba[(y * w + x) * 4..(y * w + x) * 4 + 4]
                                .copy_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
                        }
                    }
                }
            }
        }
        other => bail!("unsupported DDS FourCC {:?}", other),
    }
    Ok((w as u32, h as u32, rgba))
}

/// Convert DDS bytes directly to Switch TEX with optional Lite (`max_dim`) downsampling.
pub fn dds_to_switch_tex(dds: &[u8], max_dim: u32, opaque_alpha: bool) -> Result<Vec<u8>> {
    let (mut w, mut h, mut rgba) = decode_dds_rgba8(dds)?;
    if opaque_alpha {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }
    while w > max_dim || h > max_dim {
        let nw = (w / 2).max(1) as usize;
        let nh = (h / 2).max(1) as usize;
        let (ow, oh) = (w as usize, h as usize);
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0u32; 4];
                for dy in 0..2 {
                    for dx in 0..2 {
                        let sy = (y * 2 + dy).min(oh - 1);
                        let sx = (x * 2 + dx).min(ow - 1);
                        let p = &rgba[(sy * ow + sx) * 4..];
                        for k in 0..4 {
                            sum[k] += p[k] as u32;
                        }
                    }
                }
                for k in 0..4 {
                    next[(y * nw + x) * 4 + k] = ((sum[k] + 2) / 4) as u8;
                }
            }
        }
        w = nw as u32;
        h = nh as u32;
        rgba = next;
    }
    tex::rgba8(w, h, &rgba)
}

fn gob_height(rows: usize) -> usize {
    let g = rows.div_ceil(8);
    let mut p = 1usize;
    while p < g && p < 16 {
        p <<= 1;
    }
    p.min(16)
}

fn gob_offset(x_bytes: usize, y: usize, width_bytes: usize, gh: usize) -> usize {
    let cols = width_bytes.div_ceil(64);
    let gob = (y / (8 * gh) * cols + x_bytes / 64) * gh + (y / 8) % gh;
    512 * gob
        + ((x_bytes % 64) / 32) * 256
        + ((y % 8) / 2) * 64
        + ((x_bytes % 32) / 16) * 32
        + (y % 2) * 16
        + (x_bytes % 16)
}

fn deswizzle_blocks(src: &[u8], bw: usize, bh: usize, bpp: usize) -> Result<Vec<u8>> {
    let w_bytes = bw * bpp;
    let gh = gob_height(bh);
    let mut out = vec![0u8; bw * bh * bpp];
    for by in 0..bh {
        for bx in 0..bw {
            let off = gob_offset(bx * bpp, by, w_bytes, gh);
            let dst = (by * bw + bx) * bpp;
            if off + bpp <= src.len() {
                out[dst..dst + bpp].copy_from_slice(&src[off..off + bpp]);
            }
        }
    }
    Ok(out)
}

/// Decode mip0 of a Switch MHGU `TEX` (BC1=0x13, BC3=0x17, RGBA8=0x07) into linear RGBA8.
pub fn decode_switch_tex_mip0(raw: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    ensure!(raw.len() >= 24 && &raw[..4] == b"TEX\0", "invalid Switch TEX");
    let w2 = u32::from_le_bytes(raw[8..12].try_into()?);
    let w3 = u32::from_le_bytes(raw[12..16].try_into()?);
    let mips = (w2 & 0x3F) as usize;
    let w = ((w2 >> 6) & 0x1FFF) as usize;
    let h = ((w2 >> 19) & 0x1FFF) as usize;
    let fmt = ((w3 >> 8) & 0xFF) as u8;
    let data_start = 16 + 4 * (1 + mips);
    let mip0_off = u32::from_le_bytes(raw[20..24].try_into()?) as usize;
    let payload = raw
        .get(data_start + mip0_off..)
        .context("Switch TEX mip0 out of bounds")?;

    match fmt {
        0x07 => {
            let rgba = deswizzle_blocks(payload, w, h, 4)?;
            Ok((w as u32, h as u32, rgba))
        }
        0x13 => {
            let bw = w.div_ceil(4).max(1);
            let bh = h.div_ceil(4).max(1);
            let lin = deswizzle_blocks(payload, bw, bh, 8)?;
            let mut dds = vec![0u8; 128 + lin.len()];
            dds[0..4].copy_from_slice(b"DDS ");
            dds[4..8].copy_from_slice(&124u32.to_le_bytes());
            dds[12..16].copy_from_slice(&(h as u32).to_le_bytes());
            dds[16..20].copy_from_slice(&(w as u32).to_le_bytes());
            dds[80..84].copy_from_slice(&4u32.to_le_bytes());
            dds[84..88].copy_from_slice(b"DXT1");
            dds[128..].copy_from_slice(&lin);
            decode_dds_rgba8(&dds)
        }
        0x17 => {
            let bw = w.div_ceil(4).max(1);
            let bh = h.div_ceil(4).max(1);
            let lin = deswizzle_blocks(payload, bw, bh, 16)?;
            let mut dds = vec![0u8; 128 + lin.len()];
            dds[0..4].copy_from_slice(b"DDS ");
            dds[4..8].copy_from_slice(&124u32.to_le_bytes());
            dds[12..16].copy_from_slice(&(h as u32).to_le_bytes());
            dds[16..20].copy_from_slice(&(w as u32).to_le_bytes());
            dds[80..84].copy_from_slice(&4u32.to_le_bytes());
            dds[84..88].copy_from_slice(b"DXT5");
            dds[128..].copy_from_slice(&lin);
            decode_dds_rgba8(&dds)
        }
        other => bail!("unsupported Switch TEX format 0x{other:02x}"),
    }
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    let h = if d < 1e-6 {
        0.0
    } else if (mx - r).abs() < 1e-6 {
        (((g - b) / d) / 6.0).rem_euclid(1.0)
    } else if (mx - g).abs() < 1e-6 {
        ((((b - r) / d) + 2.0) / 6.0).rem_euclid(1.0)
    } else {
        ((((r - g) / d) + 4.0) / 6.0).rem_euclid(1.0)
    };
    let s = if mx > 1e-6 { d / mx } else { 0.0 };
    (h, s, mx)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

fn grade_palico_rgba(rgba: &mut [u8], spec: &OtomoSetSpec) {
    let force_opaque = rgba.chunks_exact(4).all(|p| p[3] >= 250);
    for px in rgba.chunks_exact_mut(4) {
        let rf = px[0] as f32 / 255.0;
        let gf = px[1] as f32 / 255.0;
        let bf = px[2] as f32 / 255.0;
        let (hh, ss, vv) = rgb_to_hsv(rf, gf, bf);
        let (nr, ng, nb) = if ss < 0.14 {
            let t = vv;
            let tr = (spec.dark_tint[0] as f32 * (1.0 - t) + spec.hi_tint[0] as f32 * t) / 255.0;
            let tg = (spec.dark_tint[1] as f32 * (1.0 - t) + spec.hi_tint[1] as f32 * t) / 255.0;
            let tb = (spec.dark_tint[2] as f32 * (1.0 - t) + spec.hi_tint[2] as f32 * t) / 255.0;
            let w = spec.blend * 0.45;
            (rf * (1.0 - w) + tr * w, gf * (1.0 - w) + tg * w, bf * (1.0 - w) + tb * w)
        } else {
            let target_h = if hh < spec.hue_split || hh > 0.88 {
                spec.primary_hue
            } else {
                spec.accent_hue
            };
            let nh = (target_h + (hh - 0.5) * 0.08).rem_euclid(1.0);
            let ns = (ss * spec.sat_mul).clamp(0.08, 1.0);
            let nv = (vv * spec.val_mul).clamp(0.04, 1.0);
            let (cr, cg, cb) = hsv_to_rgb(nh, ns, nv);
            let w = spec.blend;
            (rf * (1.0 - w) + cr * w, gf * (1.0 - w) + cg * w, bf * (1.0 - w) + cb * w)
        };
        px[0] = (nr * 255.0).round().clamp(0.0, 255.0) as u8;
        px[1] = (ng * 255.0).round().clamp(0.0, 255.0) as u8;
        px[2] = (nb * 255.0).round().clamp(0.0, 255.0) as u8;
        if force_opaque {
            px[3] = 255;
        }
    }
}

/// Zero-Asset Palico Equipment Synthesizer: builds `arc/otomo/mod/{model_id:03}/{h,b,w}.arc`
/// directly from the user's local vanilla GU `romfs/nativeNX/arc/otomo/mod/{donor_mid:03}/`!
pub fn synthesize_otomo_set_from_gu_romfs(
    gu_romfs: &Path,
    spec: &OtomoSetSpec,
    dst_native: &Path,
) -> Result<usize> {
    let old_dir = format!("ot{:03}", spec.donor_mid);
    let new_dir = format!("ot{:03}", spec.model_id);
    let mut written = 0usize;

    for (part, prefix) in [("h", "o_helm"), ("b", "o_body"), ("w", "o_we")] {
        let src = gu_romfs.join(format!("arc/otomo/mod/{:03}/{part}.arc", spec.donor_mid));
        if !src.is_file() {
            continue;
        }
        let old_stem = format!("{prefix}{:03}", spec.donor_mid);
        let new_stem = format!("{prefix}{:03}", spec.model_id);
        let src_raw = fs::read(&src)?;
        let entries = arc::entries(&src_raw)?;
        let mut out_assets = Vec::with_capacity(entries.len());
        for e in entries {
            let new_name = e.name.replace(&old_dir, &new_dir).replace(&old_stem, &new_stem);
            let mut data = e.unpack()?;
            if e.kind == arc::MATERIAL {
                replace_equal_bytes(&mut data, old_dir.as_bytes(), new_dir.as_bytes());
                replace_equal_bytes(&mut data, old_stem.as_bytes(), new_stem.as_bytes());
            } else if e.kind == arc::TEXTURE
                && !e.name.contains("common")
                && !e.name.ends_with("_BM+A")
            {
                if let Ok((w, h, mut rgba)) = decode_switch_tex_mip0(&data) {
                    grade_palico_rgba(&mut rgba, spec);
                    data = tex::rgba8(w, h, &rgba)?;
                }
            }
            out_assets.push(Asset {
                name: new_name,
                kind: e.kind,
                data,
            });
        }
        let dst = dst_native.join(format!("arc/otomo/mod/{:03}/{part}.arc", spec.model_id));
        fs::create_dir_all(dst.parent().unwrap())?;
        fs::write(&dst, arc::encode(&out_assets)?)?;
        written += 1;
    }
    Ok(written)
}
