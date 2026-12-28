//! Complete zero-asset MHGU Switch monster ARC builder for all 9 MHOL-pansion monsters:
//! - Estrellian (`em113_00`), Doom Estrellian (`em113_04`), Arbiter Estrellian (`em113_02`)
//! - Starlight / Arbiter / Calamity Butterflies (`em113_01`, `em113_03`, `em113_05`)
//! - Lightenna (`em149_00`), Poikilos Lightenna (`em149_01`)
//! - Gonngenn Hermitaur (`em151_02`)
//! Plus all 6 boss species icons (`GUI/mhol/species/*.tex`) and all 3 standalone FX ARCs
//! (`arc/mhol/arb_soul.arc`, `arc/mhol/em149_fx.arc`, `arc/mhol/em151_fx.arc`).
use crate::cry_anim::{
    CrabClipSpec, EstClipSpec, FullCryBone, GuBoneInfo, NbyCutClipSpec, NbyRawClipSpec,
    SimpleClipSpec, build_beetle_lmt, build_butterfly_lmt, build_crab_lmt, build_estrellian_lmt,
    butterfly_bone_order, butterfly_model_point, cry_to_gu, parse_full_cry_bones,
};
use crate::cry_audio::{SoundWaveSpec, build_monster_sound_bank};
use crate::cry_convert::{decode_png_rgba8, inspect_cry_chunks};
use crate::cry_fx::{
    EstrellianFxExtra, FxLayer, build_fx_bank, derive_arb_soul_arc, downsample_rgba,
    grade_crystal_rgba,
};
use crate::mt_retarget::decode_dds_rgba8;
use crate::pak::ClientIndex;
use anyhow::{Context, Result, ensure};
use flate2::read::ZlibDecoder;
use glam::{Mat4, Vec2, Vec3};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, Bone, MeshGroup, Vertex},
    mrl, tex,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;

const SCALE: f32 = 100.0;

#[inline]
fn u16_le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
#[inline]
fn u32_le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
#[inline]
fn f32_le(b: &[u8], o: usize) -> f32 {
    f32::from_bits(u32_le(b, o))
}

fn inflate_zlib_file(path: &Path) -> Result<Vec<u8>> {
    let raw = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let mut dec = ZlibDecoder::new(&raw[..]);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .with_context(|| format!("inflate {}", path.display()))?;
    Ok(out)
}

/// Load author-created clean-room combat tables (`recipes/combat_tables.bin.z`).
pub fn load_combat_tables(recipes_dir: &Path) -> Result<HashMap<String, Vec<Asset>>> {
    let buf = inflate_zlib_file(&recipes_dir.join("combat_tables.bin.z"))?;
    ensure!(buf.len() >= 8 && &buf[..4] == b"MCT1", "invalid combat_tables.bin.z header");
    let mcnt = u32_le(&buf, 4) as usize;
    let mut off = 8usize;
    let mut out = HashMap::with_capacity(mcnt);
    for _ in 0..mcnt {
        let slen = u16_le(&buf, off) as usize;
        off += 2;
        let stem = String::from_utf8(buf[off..off + slen].to_vec())?;
        off += slen;
        let ecnt = u16_le(&buf, off) as usize;
        off += 2;
        let mut assets = Vec::with_capacity(ecnt);
        for _ in 0..ecnt {
            let nlen = u16_le(&buf, off) as usize;
            off += 2;
            let name = String::from_utf8(buf[off..off + nlen].to_vec())?;
            off += nlen;
            let kind = u32_le(&buf, off);
            let dlen = u32_le(&buf, off + 4) as usize;
            off += 8;
            let data = buf[off..off + dlen].to_vec();
            off += dlen;
            assets.push(Asset { name, kind, data });
        }
        out.insert(stem, assets);
    }
    Ok(out)
}

// ---- CryEngine CHR Raw Mesh Parser ----

pub struct RawChrMesh {
    pub bones: Vec<FullCryBone>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u16>,
    pub skin_bones: Vec<[u16; 4]>,
    pub skin_weights: Vec<[f32; 4]>,
    pub subsets: Vec<(usize, usize, u32)>, // (first_idx, num_idx, mat_id)
}

pub fn parse_raw_chr_mesh(data: &[u8]) -> Result<RawChrMesh> {
    let chunks = inspect_cry_chunks(data)?;
    let bones = parse_full_cry_bones(data)?;

    let mut pos_s: Option<(usize, &[u8])> = None;
    let mut nrm_s: Option<(usize, &[u8])> = None;
    let mut uv_s: Option<(usize, &[u8])> = None;
    let mut idx_s: Option<(usize, &[u8])> = None;
    let mut int_verts: Option<&[u8]> = None;
    let mut ext2int: Option<&[u8]> = None;
    let mut subsets = Vec::new();

    for c in &chunks {
        let end = (c.offset + c.size).min(data.len());
        let Some(part) = data.get(c.offset..end) else {
            continue;
        };
        match (c.chunk_type, c.version) {
            (0xCCCC0016, 0x800) if part.len() >= 40 => {
                let stype = u32_le(part, 20);
                let count = u32_le(part, 24) as usize;
                let payload = &part[40..];
                match stype {
                    0 => pos_s = Some((count, payload)),
                    1 => nrm_s = Some((count, payload)),
                    2 => uv_s = Some((count, payload)),
                    5 => idx_s = Some((count, payload)),
                    _ => {}
                }
            }
            (0xCCCC0017, 0x800) if part.len() >= 32 => {
                let count = u32_le(part, 20) as usize;
                for i in 0..count {
                    let so = 32 + i * 36;
                    if so + 36 > part.len() {
                        break;
                    }
                    subsets.push((
                        u32_le(part, so) as usize,
                        u32_le(part, so + 4) as usize,
                        u32_le(part, so + 16),
                    ));
                }
            }
            (0xACDC0005, 0x800) if part.len() >= 48 => int_verts = Some(&part[48..]),
            (0xACDC0006, 0x800) if part.len() >= 16 => ext2int = Some(&part[16..]),
            _ => {}
        }
    }

    let (vcount, pdata) = pos_s.context("missing CHR position stream")?;
    let (icount, idata) = idx_s.context("missing CHR index stream")?;
    let mut positions = Vec::with_capacity(vcount);
    let mut normals = Vec::with_capacity(vcount);
    let mut uvs = Vec::with_capacity(vcount);
    let mut skin_bones = Vec::with_capacity(vcount);
    let mut skin_weights = Vec::with_capacity(vcount);

    for i in 0..vcount {
        positions.push([
            f32_le(pdata, i * 12),
            f32_le(pdata, i * 12 + 4),
            f32_le(pdata, i * 12 + 8),
        ]);
        if let Some((nc, nd)) = nrm_s {
            if i < nc && i * 12 + 12 <= nd.len() {
                normals.push([
                    f32_le(nd, i * 12),
                    f32_le(nd, i * 12 + 4),
                    f32_le(nd, i * 12 + 8),
                ]);
            } else {
                normals.push([0.0, 0.0, 1.0]);
            }
        } else {
            normals.push([0.0, 0.0, 1.0]);
        }
        if let Some((uc, ud)) = uv_s {
            if i < uc && i * 8 + 8 <= ud.len() {
                uvs.push([f32_le(ud, i * 8), f32_le(ud, i * 8 + 4)]);
            } else {
                uvs.push([0.0, 0.0]);
            }
        } else {
            uvs.push([0.0, 0.0]);
        }
        let mut sb = [0u16; 4];
        let mut sw = [1.0f32, 0.0, 0.0, 0.0];
        if let (Some(ivb), Some(e2i)) = (int_verts, ext2int) {
            if i * 2 + 2 <= e2i.len() {
                let iv = u16_le(e2i, i * 2) as usize;
                let base = iv * 64;
                if base + 60 <= ivb.len() {
                    for k in 0..4 {
                        sb[k] = u16_le(ivb, base + 36 + k * 2);
                        sw[k] = f32_le(ivb, base + 44 + k * 4);
                    }
                }
            }
        }
        skin_bones.push(sb);
        skin_weights.push(sw);
    }

    let mut indices = Vec::with_capacity(icount);
    for i in 0..icount {
        if i * 2 + 2 <= idata.len() {
            indices.push(u16_le(idata, i * 2));
        }
    }

    Ok(RawChrMesh {
        bones,
        positions,
        normals,
        uvs,
        indices,
        skin_bones,
        skin_weights,
        subsets,
    })
}

pub fn compute_tangents(group: &mut MeshGroup) {
    let vcount = group.vertices.len();
    let mut tan_acc = vec![Vec3::ZERO; vcount];
    let mut bitan_acc = vec![Vec3::ZERO; vcount];
    for strip in group.strips.values() {
        for tri in strip.split(|&x| x == u16::MAX) {
            if tri.len() < 3 {
                continue;
            }
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if a >= vcount || b >= vcount || c >= vcount {
                continue;
            }
            let e1 = group.vertices[b].position - group.vertices[a].position;
            let e2 = group.vertices[c].position - group.vertices[a].position;
            let du1 = group.vertices[b].uv.x - group.vertices[a].uv.x;
            let dv1 = group.vertices[b].uv.y - group.vertices[a].uv.y;
            let du2 = group.vertices[c].uv.x - group.vertices[a].uv.x;
            let dv2 = group.vertices[c].uv.y - group.vertices[a].uv.y;
            let det = du1 * dv2 - du2 * dv1;
            if det.abs() > 1e-8 {
                let inv = 1.0 / det;
                let tv = (e1 * dv2 - e2 * dv1) * inv;
                let bv = (e2 * du1 - e1 * du2) * inv;
                for idx in [a, b, c] {
                    tan_acc[idx] += tv;
                    bitan_acc[idx] += bv;
                }
            }
        }
    }
    for (i, v) in group.vertices.iter_mut().enumerate() {
        let n = v.normal;
        let t = (tan_acc[i] - n * n.dot(tan_acc[i])).normalize_or_zero();
        if t.length_squared() > 0.25 {
            v.tangent = t;
            let b = n.cross(t);
            v.bitangent = if b.dot(bitan_acc[i]) < 0.0 { -b } else { b };
        }
    }
}

fn push_tri(out: &mut Vec<u16>, i0: u16, i1: u16, i2: u16) {
    if !out.is_empty() {
        out.push(u16::MAX);
    }
    out.extend_from_slice(&[i0, i1, i2]);
}

// ---- Recipe Schema for monster_builds.json.z ----

#[derive(Debug, Deserialize)]
struct EstExtraGroupSpec {
    #[allow(dead_code)]
    group: usize,
    files: Vec<String>,
    #[serde(default)]
    stage3_glow: bool,
}

#[derive(Debug, Deserialize)]
struct EstGroupsSpec {
    body_main: Vec<String>,
    stage1_armor: Vec<String>,
    stage1_chest: Vec<String>,
    tail_intact: Vec<String>,
    stage2_butterfly: Vec<String>,
    stage2_tail_intact: Vec<String>,
    stage3_unleashed: Vec<String>,
    stage3_tail_intact: Vec<String>,
    tail_severed: Vec<String>,
    #[serde(default)]
    breakable_extra: Vec<EstExtraGroupSpec>,
}

#[derive(Debug, Deserialize)]
struct EstTexSpec {
    slot: usize,
    dds: String,
    #[serde(default)]
    glow: Option<String>,
    #[serde(default)]
    glow_div: u8,
    #[serde(default)]
    cutout: bool,
    #[serde(default)]
    wing_glow: bool,
    #[serde(default)]
    closed_eye: bool,
}

#[derive(Debug, Deserialize)]
struct NbyBodyLightSpec {
    diffuse: String,
    spec: String,
    custom: String,
    tile_u: f32,
    tile_v: f32,
    body_emissive: [f32; 3],
    wing_emissive: [f32; 3],
    body_glow: f32,
    wing_glow: f32,
}

#[derive(Debug, Deserialize)]
struct CrabMeshPartSpec {
    #[allow(dead_code)]
    name: String,
    chr: String,
    sub_mats: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CrabTexSpec {
    dds: String,
    style: String,
}

fn write_species_icon(idx: &ClientIndex, png_path: &str, dst_tex: &Path) -> Result<()> {
    let png = idx
        .read_bytes(png_path)
        .map_err(|e| anyhow::anyhow!("read icon PNG {png_path}: {e}"))?;
    let (w, h, rgba) = decode_png_rgba8(&png)?;
    let (dw, dh, drgba) = if w == 128 && h == 128 {
        (w, h, rgba)
    } else {
        // Resize cleanly to 128x128 bilinear
        let mut out = vec![0u8; 128 * 128 * 4];
        for y in 0..128usize {
            let sy = ((y as f32 + 0.5) * h as f32 / 128.0 - 0.5).clamp(0.0, (h - 1) as f32);
            let y0 = sy.floor() as usize;
            let y1 = (y0 + 1).min(h as usize - 1);
            let fy = sy - y0 as f32;
            for x in 0..128usize {
                let sx = ((x as f32 + 0.5) * w as f32 / 128.0 - 0.5).clamp(0.0, (w - 1) as f32);
                let x0 = sx.floor() as usize;
                let x1 = (x0 + 1).min(w as usize - 1);
                let fx = sx - x0 as f32;
                let o00 = (y0 * w as usize + x0) * 4;
                let o10 = (y0 * w as usize + x1) * 4;
                let o01 = (y1 * w as usize + x0) * 4;
                let o11 = (y1 * w as usize + x1) * 4;
                let dst = (y * 128 + x) * 4;
                for c in 0..4 {
                    let top = rgba[o00 + c] as f32 * (1.0 - fx) + rgba[o10 + c] as f32 * fx;
                    let bot = rgba[o01 + c] as f32 * (1.0 - fx) + rgba[o11 + c] as f32 * fx;
                    out[dst + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        (128, 128, out)
    };
    if let Some(p) = dst_tex.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(dst_tex, tex::rgba8_unmipped(dw, dh, &drgba)?)?;
    Ok(())
}

// ---- Build All Selected Monsters + Standalone FX ARCs ----

pub struct MonsterBuildContext<'a> {
    pub idx: &'a ClientIndex,
    pub recipes_dir: &'a Path,
    pub gu_romfs_nx: &'a Path,
    pub dst_nx: &'a Path,
    pub max_tex_dim: u32,
}

pub fn build_monsters_for_modules(
    ctx: &MonsterBuildContext<'_>,
    selected_modules: &[String],
    log: &mut dyn FnMut(String),
) -> Result<usize> {
    let mut tables_map = load_combat_tables(ctx.recipes_dir)?;
    let monsters_val: serde_json::Value =
        serde_json::from_slice(&inflate_zlib_file(&ctx.recipes_dir.join("monster_builds.json.z"))?)?;
    let fx_banks: HashMap<String, Vec<FxLayer>> =
        serde_json::from_slice(&inflate_zlib_file(&ctx.recipes_dir.join("fx_builds.json.z"))?)?;

    let w00_005 = fs::read(ctx.gu_romfs_nx.join("arc/weapon/w00/005.arc"))
        .context("missing GU arc/weapon/w00/005.arc")?;
    let tpl_mrl = arc::entries(&w00_005)?
        .into_iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"weapon\w00\two005\two005")
        .context("missing material template in w00/005.arc")?
        .unpack()?;
    let w00_fx = fs::read(ctx.gu_romfs_nx.join("arc/player/quest/w00.arc"))
        .context("missing GU arc/player/quest/w00.arc")?;
    let em007_arc = fs::read(ctx.gu_romfs_nx.join("arc/enemy/em007_00.arc"))
        .context("missing GU arc/enemy/em007_00.arc")?;

    let mod_set: HashSet<&str> = selected_modules.iter().map(String::as_str).collect();
    let mut fsb_cache = HashMap::new();
    let mut built = 0usize;

    let dst_enemy = ctx.dst_nx.join("arc/enemy");
    let dst_mhol = ctx.dst_nx.join("arc/mhol");
    let dst_gui = ctx.dst_nx.join("GUI/mhol/species");
    fs::create_dir_all(&dst_enemy)?;
    fs::create_dir_all(&dst_mhol)?;
    fs::create_dir_all(&dst_gui)?;

    let order = [
        "em113_00", "em113_01", "em113_02", "em113_03", "em113_04", "em113_05",
        "em149_00", "em149_01", "em151_02",
    ];
    let mut nby_shared_lmt: Option<Vec<u8>> = None;
    let mut nby_shared_groups: Option<(Vec<Bone>, Vec<MeshGroup>)> = None;

    for stem in order {
        let spec = &monsters_val[stem];
        let module = spec["module"].as_str().unwrap_or("");
        if !mod_set.contains(module) {
            continue;
        }
        let family = spec["family"].as_str().unwrap_or("");
        let combat_tables = tables_map.remove(stem).unwrap_or_default();

        match family {
            "estrellian" => {
                log(format!("Building monster {stem} (model + 149-bone rig + animations + FX + audio)..."));
                let (arc_bytes, all_assets) = build_estrellian_boss(
                    ctx,
                    stem,
                    spec,
                    &tpl_mrl,
                    &w00_fx,
                    &em007_arc,
                    &fx_banks,
                    combat_tables,
                    &mut fsb_cache,
                )?;
                fs::write(dst_enemy.join(format!("{stem}.arc")), &arc_bytes)?;
                if let Some(ipng) = spec["icon_png"].as_str() {
                    write_species_icon(ctx.idx, ipng, &dst_gui.join(format!("{stem}.tex")))?;
                }
                if stem == "em113_02" {
                    let soul_bytes = derive_arb_soul_arc(&all_assets)?;
                    fs::write(dst_mhol.join("arb_soul.arc"), soul_bytes)?;
                    log("Built standalone FX archive arc/mhol/arb_soul.arc (25 rows)".into());
                }
                built += 1;
            }
            "butterfly" => {
                log(format!("Building companion butterfly {stem} (29-bone rig + 15 clips)..."));
                let arc_bytes = build_butterfly_companion(
                    ctx,
                    stem,
                    spec,
                    &tpl_mrl,
                    combat_tables,
                )?;
                fs::write(dst_enemy.join(format!("{stem}.arc")), &arc_bytes)?;
                built += 1;
            }
            "beetle" => {
                log(format!("Building monster {stem} (39-bone rig + 146 clips + 1008 FX + 30 waves)..."));
                let arc_bytes = build_beetle_boss(
                    ctx,
                    stem,
                    spec,
                    &tpl_mrl,
                    &w00_fx,
                    &fx_banks,
                    combat_tables,
                    &mut fsb_cache,
                    &mut nby_shared_lmt,
                    &mut nby_shared_groups,
                )?;
                fs::write(dst_enemy.join(format!("{stem}.arc")), &arc_bytes)?;
                if let Some(ipng) = spec["icon_png"].as_str() {
                    write_species_icon(ctx.idx, ipng, &dst_gui.join(format!("{stem}.tex")))?;
                }
                if stem == "em149_00" {
                    let gear_layers = fx_banks.get("em149_fx").context("missing em149_fx bank")?;
                    let gear_fx_assets = build_fx_bank(
                        ctx.idx,
                        &w00_fx,
                        gear_layers,
                        r"effect\em149_fx\bank",
                        r"effect\em149_fx",
                        ctx.max_tex_dim,
                        None,
                    )?;
                    fs::write(dst_mhol.join("em149_fx.arc"), arc::encode(&gear_fx_assets)?)?;
                    log(format!(
                        "Built standalone FX archive arc/mhol/em149_fx.arc ({} assets)",
                        gear_fx_assets.len()
                    ));
                }
                built += 1;
            }
            "crab" => {
                log(format!("Building monster {stem} (44-bone rig + 175 clips + crystal grading + 86 waves)..."));
                let arc_bytes = build_crab_boss(
                    ctx,
                    stem,
                    spec,
                    &tpl_mrl,
                    &w00_fx,
                    &fx_banks,
                    combat_tables,
                    &mut fsb_cache,
                )?;
                fs::write(dst_enemy.join(format!("{stem}.arc")), &arc_bytes)?;
                if let Some(ipng) = spec["icon_png"].as_str() {
                    write_species_icon(ctx.idx, ipng, &dst_gui.join(format!("{stem}.tex")))?;
                }
                // Standalone em151_fx.arc: layers [2..4] + [8..13] of em151_02
                let crab_layers = fx_banks.get("em151_02").context("missing em151_02 fx bank")?;
                let mut gear_layers = Vec::new();
                if crab_layers.len() >= 13 {
                    gear_layers.extend_from_slice(&crab_layers[2..4]);
                    gear_layers.extend_from_slice(&crab_layers[8..13]);
                }
                let fx_assets = build_fx_bank(
                    ctx.idx,
                    &w00_fx,
                    &gear_layers,
                    r"effect\em151_fx\bank",
                    r"effect\em151_fx",
                    ctx.max_tex_dim,
                    None,
                )?;
                fs::write(dst_mhol.join("em151_fx.arc"), arc::encode(&fx_assets)?)?;
                log(format!(
                    "Built standalone FX archive arc/mhol/em151_fx.arc ({} assets)",
                    fx_assets.len()
                ));
                built += 1;
            }
            other => anyhow::bail!("unknown monster family {other}"),
        }
    }

    Ok(built)
}

// ---- Estrellian Boss Builder (em113_00 / em113_02 / em113_04) ----

#[allow(clippy::too_many_arguments)]
fn build_estrellian_boss(
    ctx: &MonsterBuildContext<'_>,
    stem: &str,
    spec: &serde_json::Value,
    tpl_mrl: &[u8],
    w00_fx: &[u8],
    em007_arc: &[u8],
    fx_banks: &HashMap<String, Vec<FxLayer>>,
    combat_tables: Vec<Asset>,
    fsb_cache: &mut HashMap<String, HashMap<String, (Vec<u8>, u32, u16)>>,
) -> Result<(Vec<u8>, Vec<Asset>)> {
    let variant = spec["variant"].as_u64().unwrap_or(0);
    let skel_path = spec["skeleton_chr"].as_str().context("skeleton_chr")?;
    let kept_names: Vec<String> = serde_json::from_value(spec["kept_bones"].clone())?;
    let m028_chr_path = spec["m028_chr"].as_str().context("m028_chr")?;
    let m028_fly_caf = spec["m028_fly_caf"].as_str().context("m028_fly_caf")?;
    let m028_ratio = spec["m028_ratio"].as_f64().unwrap_or(0.5 / 0.7) as f32;
    let groups_spec: EstGroupsSpec = serde_json::from_value(spec["groups"].clone())?;
    let tex_specs: Vec<EstTexSpec> = serde_json::from_value(spec["textures"].clone())?;
    let clips: Vec<EstClipSpec> = serde_json::from_value(spec["clips"].clone())?;
    let sound_path = spec["sound_path"].as_str().context("sound_path")?;
    let sound_waves: Vec<SoundWaveSpec> = serde_json::from_value(spec["sounds"].clone())?;
    let fx_key = spec["fx_bank"].as_str().context("fx_bank")?;
    let pel_path = spec["pel_path"].as_str().context("pel_path")?;
    let fx_dir = spec["fx_dir"].as_str().context("fx_dir")?;

    let master = parse_full_cry_bones(
        &ctx.idx
            .read_bytes(skel_path)
            .map_err(|e| anyhow::anyhow!("read {skel_path}: {e}"))?,
    )?;
    let master_by_name: HashMap<String, usize> =
        master.iter().map(|b| (b.name.clone(), b.idx)).collect();

    // Build exact 84-bone body hierarchy in kept_names order
    let mut master_to_gu: HashMap<usize, usize> = HashMap::new();
    let mut gu_bones: Vec<GuBoneInfo> = Vec::with_capacity(149);
    let mut gu_by_name: HashMap<String, usize> = HashMap::new();

    for (gi, bname) in kept_names.iter().enumerate() {
        let mi = *master_by_name
            .get(bname)
            .with_context(|| format!("missing bone {bname} in {skel_path}"))?;
        master_to_gu.insert(mi, gi);
        let mb = &master[mi];
        let gp = if mb.parent_idx >= 0 {
            master_to_gu.get(&(mb.parent_idx as usize)).copied()
        } else {
            None
        };
        let wpos = cry_to_gu(mb.world_pos, SCALE);
        let lpos = match gp {
            None => wpos,
            Some(p) => {
                let pw = gu_bones[p].world_pos;
                [wpos[0] - pw[0], wpos[1] - pw[1], wpos[2] - pw[2]]
            }
        };
        gu_bones.push(GuBoneInfo {
            parent: gp,
            master_idx: Some(mi),
            local_pos: lpos,
            world_pos: wpos,
        });
        gu_by_name.insert(bname.clone(), gi);
    }

    // Fallback remap for dropped bones (walk up to nearest kept ancestor)
    let mut full_master_to_gu = vec![0usize; master.len()];
    for mb in &master {
        let mut cur = mb.idx;
        while cur > 0 && !master_to_gu.contains_key(&cur) {
            let p = master[cur].parent_idx;
            if p < 0 {
                break;
            }
            cur = p as usize;
        }
        full_master_to_gu[mb.idx] = *master_to_gu.get(&cur).unwrap_or(&0);
    }

    // Append 10 companion M028 butterflies (65 bones -> total 149 bones, exact swarm_rig.py!)
    let m028_raw = ctx
        .idx
        .read_bytes(m028_chr_path)
        .map_err(|e| anyhow::anyhow!("read {m028_chr_path}: {e}"))?;
    let m028_mesh = parse_raw_chr_mesh(&m028_raw)?;
    let m028_parts: Vec<&FullCryBone> = m028_mesh
        .bones
        .iter()
        .filter(|b| b.name.starts_with("WL") || b.name.starts_with("WR"))
        .collect();
    let mut comp_origins = Vec::with_capacity(10);
    let mut comp_maps: Vec<HashMap<String, usize>> = Vec::with_capacity(10);

    for i in 0..10 {
        let root = if i < 5 {
            *gu_by_name.get(&format!("Bone_fly0{}", i + 1)).unwrap_or(&0)
        } else {
            let idx = gu_bones.len();
            gu_bones.push(GuBoneInfo {
                parent: None,
                master_idx: None,
                local_pos: [0.0; 3],
                world_pos: [0.0; 3],
            });
            gu_by_name.insert(format!("Companion{i}"), idx);
            idx
        };
        comp_origins.push(gu_bones[root].world_pos);
        let mut map = HashMap::new();
        map.insert("BD00".to_string(), root);
        for wing in &m028_parts {
            let v = [
                wing.world_pos[0] - m028_mesh.bones[1].world_pos[0],
                wing.world_pos[1] - m028_mesh.bones[1].world_pos[1],
                wing.world_pos[2] - m028_mesh.bones[1].world_pos[2],
            ];
            let local = cry_to_gu(v, m028_ratio * SCALE);
            let rw = gu_bones[root].world_pos;
            let world = [rw[0] + local[0], rw[1] + local[1], rw[2] + local[2]];
            let idx = gu_bones.len();
            gu_bones.push(GuBoneInfo {
                parent: Some(root),
                master_idx: None,
                local_pos: local,
                world_pos: world,
            });
            gu_by_name.insert(format!("Fly{i}_{}", wing.name), idx);
            map.insert(wing.name.clone(), idx);
        }
        if let Some(&wl) = map.get("WL00") {
            map.insert("NUS_WL00".to_string(), wl);
        }
        if let Some(&wr) = map.get("WR00") {
            map.insert("NUS_WR00".to_string(), wr);
        }
        comp_maps.push(map);
    }
    ensure!(gu_bones.len() == 149, "expected 149 Estrellian bones, got {}", gu_bones.len());

    // Helper to build a DrawGroup from a list of .chr files in ClientIndex
    let build_est_group = |files: &[String], override_qi_mat: bool, stage3_glow: bool| -> Result<MeshGroup> {
        let mut vertices = Vec::new();
        let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
        for fpath in files {
            let raw = ctx
                .idx
                .read_bytes(fpath)
                .map_err(|e| anyhow::anyhow!("read {fpath}: {e}"))?;
            let cm = parse_raw_chr_mesh(&raw)?;
            let is_qi = fpath.to_ascii_lowercase().contains("_qi");
            let is_insect = fpath.to_ascii_lowercase().contains("insect");
            let mut l2gu = vec![0usize; cm.bones.len()];
            for lb in &cm.bones {
                let mi = *master_by_name.get(&lb.name).unwrap_or(&0);
                l2gu[lb.idx] = full_master_to_gu[mi];
            }
            let base_v = vertices.len() as u16;
            for i in 0..cm.positions.len() {
                let p = cry_to_gu(cm.positions[i], SCALE);
                let n = cry_to_gu(cm.normals[i], 1.0);
                let mut merged: BTreeMap<u8, f32> = BTreeMap::new();
                for k in 0..4 {
                    let w = cm.skin_weights[i][k];
                    if w <= 1e-6 {
                        continue;
                    }
                    let bi = cm.skin_bones[i][k] as usize;
                    let gbi = *l2gu.get(bi).unwrap_or(&0) as u8;
                    *merged.entry(gbi).or_insert(0.0) += w;
                }
                let mut pairs: Vec<(u8, f32)> = merged.into_iter().collect();
                pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
                pairs.truncate(4);
                if pairs.is_empty() {
                    pairs.push((0, 1.0));
                }
                let wsum: f32 = pairs.iter().map(|x| x.1).sum();
                let mut bs = [0u8; 4];
                let mut ws = [0.0f32; 4];
                for (k, (b, w)) in pairs.into_iter().enumerate() {
                    bs[k] = b;
                    ws[k] = w / wsum;
                }
                vertices.push(Vertex {
                    position: Vec3::from_array(p),
                    normal: Vec3::from_array(n).normalize_or_zero(),
                    uv: Vec2::from_array(cm.uvs[i]),
                    tangent: Vec3::ZERO,
                    bitangent: Vec3::ZERO,
                    bones: bs,
                    weights: ws,
                });
            }
            for &(fi, ni, mat_id) in &cm.subsets {
                if stage3_glow && mat_id == 0 {
                    // Skip eyes when duplicating body_main into Stage-3 unleashed glow
                    continue;
                }
                let mut gmat = if is_insect {
                    5
                } else if override_qi_mat && is_qi {
                    6
                } else {
                    mat_id.min(5)
                };
                if stage3_glow {
                    if gmat == 1 {
                        gmat = 9;
                    } else if gmat == 3 {
                        gmat = 10;
                    }
                }
                let out = strips.entry(gmat).or_default();
                for t in (0..ni).step_by(3) {
                    if fi + t + 2 < cm.indices.len() {
                        push_tri(
                            out,
                            base_v + cm.indices[fi + t],
                            base_v + cm.indices[fi + t + 1],
                            base_v + cm.indices[fi + t + 2],
                        );
                    }
                }
            }
        }
        let mut mg = MeshGroup { vertices, strips };
        compute_tangents(&mut mg);
        Ok(mg)
    };

    // Groups 0..4
    let mut g0 = build_est_group(&groups_spec.body_main, false, false)?;
    // Split eyes (mat 0) out of group 0 -> groups 15 (open_eyes) & 16 (closed_eyes)
    let eye_strip = g0.strips.remove(&0).unwrap_or_default();
    let mut eye_vset: Vec<u16> = eye_strip
        .iter()
        .copied()
        .filter(|&x| x != u16::MAX)
        .collect();
    eye_vset.sort_unstable();
    eye_vset.dedup();
    let eye_lookup: HashMap<u16, u16> = eye_vset
        .iter()
        .enumerate()
        .map(|(ni, &oi)| (oi, ni as u16))
        .collect();
    let open_eye_verts: Vec<Vertex> = eye_vset
        .iter()
        .map(|&oi| {
            let v = &g0.vertices[oi as usize];
            Vertex { ..*v }
        })
        .collect();
    let eye_remapped: Vec<u16> = eye_strip
        .iter()
        .map(|&x| if x == u16::MAX { u16::MAX } else { eye_lookup[&x] })
        .collect();
    let closed_eye_verts: Vec<Vertex> = open_eye_verts
        .iter()
        .map(|v| {
            let u = 0.5 + (v.position.z - 703.0) / 18.0;
            let h = (0.5 + (v.position.y - 364.5) / 18.0).clamp(0.01, 0.99);
            Vertex {
                uv: Vec2::new(u, h),
                ..*v
            }
        })
        .collect();
    let mut g_open_eyes = MeshGroup {
        vertices: open_eye_verts,
        strips: [(0, eye_remapped.clone())].into(),
    };
    let mut g_closed_eyes = MeshGroup {
        vertices: closed_eye_verts,
        strips: [(8, eye_remapped)].into(),
    };
    compute_tangents(&mut g_open_eyes);
    compute_tangents(&mut g_closed_eyes);

    let g1 = build_est_group(&groups_spec.stage1_armor, false, false)?;
    let g2 = build_est_group(&groups_spec.tail_intact, false, false)?;
    let g3 = build_est_group(&groups_spec.stage2_butterfly, true, false)?;
    let g4 = build_est_group(&groups_spec.stage3_unleashed, true, variant == 2)?;
    let g17 = build_est_group(&groups_spec.stage2_tail_intact, true, false)?;
    let g18 = build_est_group(&groups_spec.stage3_tail_intact, true, variant == 2)?;

    // Build 10 individual flying butterfly DrawGroups (groups 5..14)
    let m028_pivot = cry_to_gu(m028_mesh.bones[1].world_pos, SCALE);
    let mut fly_draws = Vec::with_capacity(10);
    for ci in 0..10 {
        let cmap = &comp_maps[ci];
        let origin = comp_origins[ci];
        let bd_fb = cmap["BD00"];
        let mut l2gu = vec![bd_fb; m028_mesh.bones.len()];
        for lb in &m028_mesh.bones {
            l2gu[lb.idx] = *cmap.get(&lb.name).unwrap_or(&bd_fb);
        }
        let mut verts = Vec::with_capacity(m028_mesh.positions.len());
        for i in 0..m028_mesh.positions.len() {
            let p_raw = cry_to_gu(m028_mesh.positions[i], SCALE);
            let p = [
                origin[0] + (p_raw[0] - m028_pivot[0]) * m028_ratio,
                origin[1] + (p_raw[1] - m028_pivot[1]) * m028_ratio,
                origin[2] + (p_raw[2] - m028_pivot[2]) * m028_ratio,
            ];
            let n = cry_to_gu(m028_mesh.normals[i], 1.0);
            let mut merged: BTreeMap<u8, f32> = BTreeMap::new();
            for k in 0..4 {
                let w = m028_mesh.skin_weights[i][k];
                if w <= 1e-6 {
                    continue;
                }
                let bi = m028_mesh.skin_bones[i][k] as usize;
                let gbi = *l2gu.get(bi).unwrap_or(&bd_fb) as u8;
                *merged.entry(gbi).or_insert(0.0) += w;
            }
            let mut pairs: Vec<(u8, f32)> = merged.into_iter().collect();
            pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
            pairs.truncate(4);
            if pairs.is_empty() {
                pairs.push((bd_fb as u8, 1.0));
            }
            let wsum: f32 = pairs.iter().map(|x| x.1).sum();
            let mut bs = [0u8; 4];
            let mut ws = [0.0f32; 4];
            for (k, (b, w)) in pairs.into_iter().enumerate() {
                bs[k] = b;
                ws[k] = w / wsum;
            }
            verts.push(Vertex {
                position: Vec3::from_array(p),
                normal: Vec3::from_array(n).normalize_or_zero(),
                uv: Vec2::from_array(m028_mesh.uvs[i]),
                tangent: Vec3::ZERO,
                bitangent: Vec3::ZERO,
                bones: bs,
                weights: ws,
            });
        }
        let mut strip = Vec::new();
        for &(fi, ni, _) in &m028_mesh.subsets {
            for t in (0..ni).step_by(3) {
                if fi + t + 2 < m028_mesh.indices.len() {
                    push_tri(
                        &mut strip,
                        m028_mesh.indices[fi + t],
                        m028_mesh.indices[fi + t + 1],
                        m028_mesh.indices[fi + t + 2],
                    );
                }
            }
        }
        let mut mg = MeshGroup {
            vertices: verts,
            strips: [(7, strip)].into(),
        };
        compute_tangents(&mut mg);
        fly_draws.push(mg);
    }

    let mut groups = Vec::with_capacity(30);
    groups.push(g0);
    groups.push(g1);
    groups.push(g2);
    groups.push(g3);
    groups.push(g4);
    groups.extend(fly_draws);
    groups.push(g_open_eyes);
    groups.push(g_closed_eyes);
    groups.push(g17);
    groups.push(g18);
    if !groups_spec.stage1_chest.is_empty() {
        groups.push(build_est_group(&groups_spec.stage1_chest, false, false)?);
    }
    for ex in &groups_spec.breakable_extra {
        groups.push(build_est_group(&ex.files, false, ex.stage3_glow)?);
    }

    // ---- Textures & MRL ----
    let dir = format!(r"enemy\em113\{stem}");
    let mod_path = format!(r"{dir}\mod\{stem}");
    let mut assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut mat_names = Vec::new();
    let mut materials = Vec::new();

    for ts in &tex_specs {
        let (mut w, mut h, mut rgba) = if ts.closed_eye {
            let mut px = Vec::with_capacity(64 * 64 * 4);
            for y in 0..64 {
                for x in 0..64 {
                    let u = (x as f32 - 32.0) / 32.0;
                    let seam = (y as f32 - (29.0 + u * u * 6.0)).abs();
                    let light = (seam / 4.0).clamp(0.0, 1.0) * (1.0 - 0.35 * u * u);
                    px.extend_from_slice(&[
                        14 + (48.0 * light) as u8,
                        10 + (30.0 * light) as u8,
                        16 + (31.0 * light) as u8,
                        255,
                    ]);
                }
            }
            (64u32, 64u32, px)
        } else {
            let raw = ctx
                .idx
                .read_bytes(&ts.dds)
                .map_err(|e| anyhow::anyhow!("read {}: {e}", ts.dds))?;
            decode_dds_rgba8(&raw)?
        };
        if let Some(ref gpath) = ts.glow {
            if let Ok(graw) = ctx.idx.read_bytes(gpath) {
                if let Ok((mw, mh, glow)) = decode_dds_rgba8(&graw) {
                    let div = ts.glow_div.max(1);
                    for (n, px) in rgba.chunks_exact_mut(4).enumerate() {
                        let x = (n as u32 % w) * mw / w;
                        let y = (n as u32 / w) * mh / h;
                        let off = 4 * (y * mw + x) as usize;
                        for ch in 0..3 {
                            px[ch] = px[ch].saturating_add(glow[off + ch] / div);
                        }
                    }
                }
            }
        }
        if ts.wing_glow {
            for px in rgba.chunks_exact_mut(4) {
                for ch in &mut px[..3] {
                    *ch = (f32::from(*ch) * 1.05 + 2.0).min(255.0) as u8;
                }
            }
        }
        if !ts.cutout {
            for px in rgba.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
        let ds = downsample_rgba(w, h, rgba, ctx.max_tex_dim);
        w = ds.0;
        h = ds.1;
        rgba = ds.2;

        let tpath = format!(r"{dir}\tex\{stem}_{:02}", ts.slot);
        tex_paths.push(tpath.clone());
        assets.push(Asset {
            name: tpath,
            kind: arc::TEXTURE,
            data: tex::rgba8(w, h, &rgba)?,
        });
        let mname = format!("{stem}_m{:02}", ts.slot);
        mat_names.push(mname.clone());
        materials.push(mrl::Material {
            name: mname,
            albedo: ts.slot,
            cutout: ts.cutout,
        });
    }
    let spec_idx = tex_paths.len();
    let soft_spec = format!(r"{dir}\tex\soft_spec");
    tex_paths.push(soft_spec.clone());
    assets.push(Asset {
        name: soft_spec,
        kind: arc::TEXTURE,
        data: tex::rgba8(4, 4, &[14u8, 14, 14, 255].repeat(16))?,
    });

    let mut mrl_data = mrl::encode(tpl_mrl, &tex_paths, &materials, spec_idx)?;
    mrl::show_backfaces(&mut mrl_data)?;
    assets.push(Asset {
        name: mod_path.clone(),
        kind: arc::MATERIAL,
        data: mrl_data.clone(),
    });

    let bones: Vec<Bone> = gu_bones
        .iter()
        .map(|b| Bone {
            parent: b.parent.map(|p| p as u8),
            local: Mat4::from_translation(Vec3::from_array(b.local_pos)),
            world: Mat4::from_translation(Vec3::from_array(b.world_pos)),
        })
        .collect();
    assets.push(Asset {
        name: mod_path.clone(),
        kind: arc::MODEL,
        data: model::encode(&bones, &groups, &mat_names)?,
    });

    // Severed tail static prop
    let tl02_pos = gu_bones[*gu_by_name.get("TL02").unwrap_or(&0)].world_pos;
    let mut tail_group = build_est_group(&groups_spec.tail_severed, false, false)?;
    let min_y = tail_group
        .vertices
        .iter()
        .map(|v| v.position.y)
        .fold(f32::INFINITY, f32::min);
    let min_y = if min_y.is_finite() { min_y } else { 0.0 };
    for v in &mut tail_group.vertices {
        v.position.x -= tl02_pos[0];
        v.position.y = v.position.y - min_y + 10.0;
        v.position.z -= tl02_pos[2];
    }
    let tail_path = format!("{mod_path}_tail");
    assets.push(Asset {
        name: tail_path.clone(),
        kind: arc::MATERIAL,
        data: mrl_data,
    });
    assets.push(Asset {
        name: tail_path,
        kind: arc::MODEL,
        data: model::static_prop(&tail_group, &mat_names)?,
    });

    // ---- LMT v67 (48 or 60 real CryEngine .caf animations!) ----
    let lmt = build_estrellian_lmt(
        ctx.idx,
        &master,
        &gu_bones,
        &gu_by_name,
        &m028_mesh.bones,
        m028_fly_caf,
        m028_ratio,
        &clips,
    )?;
    assets.push(Asset {
        name: format!(r"{dir}\mot\{stem}_pose"),
        kind: arc::MOTION,
        data: lmt,
    });

    // ---- Original Author Combat Tables (BDD/DTB/DTT/DTP/HAGI/HDE/HTS/EMC/AREA/option.lmt) ----
    assets.extend(combat_tables);

    // ---- FX Bank (PEL + EFL + MOD + MRL + TEX) ----
    let fx_layers = fx_banks
        .get(fx_key)
        .with_context(|| format!("missing FX bank {fx_key}"))?;
    let bd02_idx = *gu_by_name.get("BD02_root_1").unwrap_or(&0);
    let bd02_origin = Vec3::from_array(gu_bones[bd02_idx].world_pos);
    let fly0_origin = Vec3::from_array(comp_origins[0]);
    let fx_assets = build_fx_bank(
        ctx.idx,
        w00_fx,
        fx_layers,
        pel_path,
        fx_dir,
        ctx.max_tex_dim,
        Some(EstrellianFxExtra {
            diablos_arc: em007_arc,
            include_gs_wind: variant == 2,
            force_alpha_blend: variant != 2,
            flight_group: &groups[5],
            flight_origin: fly0_origin,
            butterfly_tex_path: &tex_paths[7],
            body_groups: &groups,
            bd02_joint: bd02_idx as u8,
            bd02_origin,
        }),
    )?;
    assets.extend(fx_assets);

    // ---- Sound Bank (FSB5 MP3 -> Switch DSP-ADPCM WAVE/SBKR/SRQR) ----
    let sound_assets =
        build_monster_sound_bank(ctx.idx, sound_path, &sound_waves, fsb_cache, false)?;
    assets.extend(sound_assets);

    let arc_bytes = arc::encode(&assets)?;
    Ok((arc_bytes, assets))
}

// ---- Butterfly Companion Builder (em113_01 / em113_03 / em113_05) ----
// Exact 1:1 port of `patch22/extract_flight.py` + `patch27/builder/src/arbiter.rs`:
// - Bone order [0=MH_ROOT, 1=BD00, 11=WL00, 14=WR00, ...rest], WL00/WR00 reparented to BD00
// - Scale = 55.0 centered on BD00 + HOVER_Y = 105.0 (radius 274.6, NOT 499.2!)
// - Two subsets (body + translucent wing membranes) preserved cleanly!

fn build_butterfly_companion(
    ctx: &MonsterBuildContext<'_>,
    stem: &str,
    spec: &serde_json::Value,
    tpl_mrl: &[u8],
    combat_tables: Vec<Asset>,
) -> Result<Vec<u8>> {
    let variant = spec["variant"].as_u64().unwrap_or(1);
    let chr_path = spec["chr"].as_str().context("chr")?;
    let dds_path = spec["dds"].as_str().context("dds")?;
    let glow_path = spec["glow"].as_str();
    let clips: Vec<SimpleClipSpec> = serde_json::from_value(spec["clips"].clone())?;

    let raw_chr = ctx
        .idx
        .read_bytes(chr_path)
        .map_err(|e| anyhow::anyhow!("read {chr_path}: {e}"))?;
    let cm = parse_raw_chr_mesh(&raw_chr)?;
    let n_bones = cm.bones.len();
    ensure!(n_bones == 29, "expected 29 m028 bones, got {n_bones}");

    let (order, _) = butterfly_bone_order(n_bones);
    let mut inv_order = vec![0usize; n_bones];
    for (new_i, &orig_i) in order.iter().enumerate() {
        inv_order[orig_i] = new_i;
    }
    let parents: Vec<Option<u8>> = order
        .iter()
        .map(|&orig_i| {
            if orig_i == 0 {
                None
            } else if orig_i == 11 || orig_i == 14 {
                Some(1u8)
            } else {
                Some(inv_order[cm.bones[orig_i].parent_idx as usize] as u8)
            }
        })
        .collect();

    let bd00_wpos = cm.bones[1].world_pos;
    let mut bind = vec![[0.0f32; 3]; n_bones];
    for i in 1..n_bones {
        bind[i] = butterfly_model_point(cm.bones[order[i]].world_pos, bd00_wpos);
    }

    let mut bones = Vec::with_capacity(n_bones);
    for i in 0..n_bones {
        let wp = Vec3::from_array(bind[i]);
        let lp = match parents[i] {
            None => wp,
            Some(p) => wp - Vec3::from_array(bind[p as usize]),
        };
        bones.push(Bone {
            parent: parents[i],
            local: Mat4::from_translation(lp),
            world: Mat4::from_translation(wp),
        });
    }

    let mut verts = Vec::with_capacity(cm.positions.len());
    for i in 0..cm.positions.len() {
        let p = butterfly_model_point(cm.positions[i], bd00_wpos);
        let n = cry_to_gu(cm.normals[i], 1.0);
        let mut pairs: Vec<(f32, u8)> = Vec::with_capacity(4);
        let mut sum = 0.0f32;
        for k in 0..4 {
            let w = cm.skin_weights[i][k];
            if w > 1e-6 {
                let orig_b = cm.skin_bones[i][k] as usize;
                let nb = *inv_order.get(orig_b).unwrap_or(&0) as u8;
                pairs.push((w, nb));
                sum += w;
            }
        }
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut bs = [0u8; 4];
        let mut ws = [0.0f32; 4];
        if sum > 1e-6 {
            for (k, (w, b)) in pairs.into_iter().take(4).enumerate() {
                bs[k] = b;
                ws[k] = w / sum;
            }
        } else {
            ws[0] = 1.0;
        }
        verts.push(Vertex {
            position: Vec3::from_array(p),
            normal: Vec3::from_array(n).normalize_or_zero(),
            uv: Vec2::from_array(cm.uvs[i]),
            tangent: Vec3::ZERO,
            bitangent: Vec3::ZERO,
            bones: bs,
            weights: ws,
        });
    }

    // Preserve 2 subsets (subset 0 = body, subset 1 = translucent wing membranes)
    let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    for (si, &(fi, ni, _)) in cm.subsets.iter().enumerate() {
        let mat_slot = if variant == 3 && si > 0 { 1u32 } else { 0u32 };
        let out = strips.entry(mat_slot).or_default();
        for t in (0..ni).step_by(3) {
            if fi + t + 2 < cm.indices.len() {
                push_tri(
                    out,
                    cm.indices[fi + t],
                    cm.indices[fi + t + 1],
                    cm.indices[fi + t + 2],
                );
            }
        }
    }
    let mut group = MeshGroup {
        vertices: verts,
        strips,
    };
    compute_tangents(&mut group);

    let dir = format!(r"enemy\em113\{stem}");
    let mod_path = format!(r"{dir}\mod\{stem}");
    let (mut w, mut h, mut rgba) = decode_dds_rgba8(
        &ctx.idx
            .read_bytes(dds_path)
            .map_err(|e| anyhow::anyhow!("read {dds_path}: {e}"))?,
    )?;
    if let Some(gp) = glow_path {
        if let Ok(graw) = ctx.idx.read_bytes(gp) {
            if let Ok((mw, mh, glow)) = decode_dds_rgba8(&graw) {
                for (n, px) in rgba.chunks_exact_mut(4).enumerate() {
                    let x = (n as u32 % w) * mw / w;
                    let y = (n as u32 / w) * mh / h;
                    let off = 4 * (y * mw + x) as usize;
                    for ch in 0..3 {
                        px[ch] = px[ch].saturating_add(glow[off + ch] / 2);
                    }
                }
            }
        }
    }
    let ds = downsample_rgba(w, h, rgba, ctx.max_tex_dim);
    w = ds.0;
    h = ds.1;
    rgba = ds.2;

    let t0 = format!(r"{dir}\tex\{stem}_00");
    let sp = format!(r"{dir}\tex\{stem}_sp00");
    let tex_paths = vec![t0.clone(), sp.clone()];
    let mut mat_names = vec![format!("{stem}_m00")];
    let mut mats = vec![mrl::Material {
        name: mat_names[0].clone(),
        albedo: 0,
        cutout: true,
    }];
    if variant == 3 {
        mat_names.push(format!("{stem}_m01"));
        mats.push(mrl::Material {
            name: mat_names[1].clone(),
            albedo: 0,
            cutout: true,
        });
    }
    let mut mrl_data = mrl::encode(tpl_mrl, &tex_paths, &mats, 1)?;
    mrl::show_backfaces(&mut mrl_data)?;

    let lmt = build_butterfly_lmt(ctx.idx, &cm.bones, &clips)?;
    let mut assets = vec![
        Asset { name: t0, kind: arc::TEXTURE, data: tex::rgba8(w, h, &rgba)? },
        Asset { name: sp, kind: arc::TEXTURE, data: tex::rgba8(4, 4, &[12u8, 12, 12, 255].repeat(16))? },
        Asset { name: mod_path.clone(), kind: arc::MATERIAL, data: mrl_data },
        Asset { name: mod_path, kind: arc::MODEL, data: model::encode(&bones, &[group], &mat_names)? },
        Asset { name: format!(r"{dir}\mot\{stem}_pose"), kind: arc::MOTION, data: lmt },
    ];
    assets.extend(combat_tables);
    arc::encode(&assets)
}

// ---- Beetle Boss Builder (em149_00 / em149_01) ----

fn bake_beetle_body_light(
    idx: &ClientIndex,
    st: &NbyBodyLightSpec,
    max_dim: u32,
) -> Result<((u32, u32, Vec<u8>), (u32, u32, Vec<u8>))> {
    let (w, h, diff_raw) = decode_dds_rgba8(
        &idx.read_bytes(&st.diffuse)
            .map_err(|e| anyhow::anyhow!("read {}: {e}", st.diffuse))?,
    )?;
    let (sw, sh, spec_raw) = decode_dds_rgba8(
        &idx.read_bytes(&st.spec)
            .map_err(|e| anyhow::anyhow!("read {}: {e}", st.spec))?,
    )?;
    let (cw, ch, cust_raw) = decode_dds_rgba8(
        &idx.read_bytes(&st.custom)
            .map_err(|e| anyhow::anyhow!("read {}: {e}", st.custom))?,
    )?;

    // Modal baseline of specular alpha (exact body_light.py)
    let mut hist = [0u32; 256];
    for p in spec_raw.chunks_exact(4) {
        hist[p[3] as usize] += 1;
    }
    let floor_u8 = hist
        .iter()
        .enumerate()
        .max_by_key(|&(_, &c)| c)
        .map(|(i, _)| i)
        .unwrap_or(10);
    let floor = floor_u8 as f32 / 255.0;
    let denom = (1.0 - floor).max(1e-4);

    let mut skin = vec![0u8; (w * h * 4) as usize];
    let mut wing = vec![0u8; (w * h * 4) as usize];
    let wing_rgb = [
        st.wing_emissive[0].clamp(0.0, 1.0).powf(1.0 / 2.2),
        st.wing_emissive[1].clamp(0.0, 1.0).powf(1.0 / 2.2),
        st.wing_emissive[2].clamp(0.0, 1.0).powf(1.0 / 2.2),
    ];
    let wing_a_mul = st.wing_glow / st.body_glow.max(1.0);

    for y in 0..h {
        let cy = (((y as f32 + 0.5) * st.tile_v / h as f32 * ch as f32) as usize) % ch as usize;
        let sy = (y * sh / h).min(sh - 1);
        for x in 0..w {
            let cx = (((x as f32 + 0.5) * st.tile_u / w as f32 * cw as f32) as usize) % cw as usize;
            let sx = (x * sw / w).min(sw - 1);
            let o = ((y * w + x) * 4) as usize;
            let so = ((sy * sw + sx) * 4) as usize;
            let co = ((cy * cw as usize + cx) * 4) as usize;

            let mask = ((spec_raw[so + 3] as f32 / 255.0 - floor).max(0.0)) / denom;
            let dr = diff_raw[o] as f32 / 255.0;
            let dg = diff_raw[o + 1] as f32 / 255.0;
            let db = diff_raw[o + 2] as f32 / 255.0;
            let da = diff_raw[o + 3] as f32 / 255.0;

            let cr = (cust_raw[co] as f32 / 255.0).powf(2.2);
            let cg = (cust_raw[co + 1] as f32 / 255.0).powf(2.2);
            let cb = (cust_raw[co + 2] as f32 / 255.0).powf(2.2);

            let lr = cr * st.body_emissive[0] * mask * st.body_glow;
            let lg = cg * st.body_emissive[1] * mask * st.body_glow;
            let lb = cb * st.body_emissive[2] * mask * st.body_glow;

            let sr = (dr.powf(2.2) + lr / (1.0 + lr)).min(1.0).powf(1.0 / 2.2);
            let sg = (dg.powf(2.2) + lg / (1.0 + lg)).min(1.0).powf(1.0 / 2.2);
            let sb = (db.powf(2.2) + lb / (1.0 + lb)).min(1.0).powf(1.0 / 2.2);
            let sa = if diff_raw[o + 3] < 15 { 0u8 } else { 255u8 };

            skin[o] = (sr * 255.0).round() as u8;
            skin[o + 1] = (sg * 255.0).round() as u8;
            skin[o + 2] = (sb * 255.0).round() as u8;
            skin[o + 3] = sa;

            wing[o] = (wing_rgb[0] * 255.0).round() as u8;
            wing[o + 1] = (wing_rgb[1] * 255.0).round() as u8;
            wing[o + 2] = (wing_rgb[2] * 255.0).round() as u8;
            wing[o + 3] = ((da * wing_a_mul).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }

    Ok((
        downsample_rgba(w, h, skin, max_dim),
        downsample_rgba(w, h, wing, max_dim),
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_beetle_boss(
    ctx: &MonsterBuildContext<'_>,
    stem: &str,
    spec: &serde_json::Value,
    tpl_mrl: &[u8],
    w00_fx: &[u8],
    fx_banks: &HashMap<String, Vec<FxLayer>>,
    combat_tables: Vec<Asset>,
    fsb_cache: &mut HashMap<String, HashMap<String, (Vec<u8>, u32, u16)>>,
    shared_lmt: &mut Option<Vec<u8>>,
    shared_mesh: &mut Option<(Vec<Bone>, Vec<MeshGroup>)>,
) -> Result<Vec<u8>> {
    let skel_path = spec["skeleton_chr"].as_str().context("skeleton_chr")?;
    let group_chrs: Vec<String> = serde_json::from_value(spec["group_chrs"].clone())?;
    let body_light: Vec<NbyBodyLightSpec> = serde_json::from_value(spec["body_light"].clone())?;
    let spec_dds = spec["spec_dds"].as_str().context("spec_dds")?;
    let raw_clips: Vec<NbyRawClipSpec> = serde_json::from_value(spec["raw_clips"].clone())?;
    let cut_clips: Vec<NbyCutClipSpec> = serde_json::from_value(spec["cut_clips"].clone())?;
    let wings_open = spec["wings_open_caf"].as_str().context("wings_open_caf")?;
    let wings_close = spec["wings_close_caf"].as_str().context("wings_close_caf")?;
    let wings_opening = spec["wings_opening_caf"].as_str().context("wings_opening_caf")?;
    let sound_path = spec["sound_path"].as_str().context("sound_path")?;
    let sound_waves: Vec<SoundWaveSpec> = serde_json::from_value(spec["sounds"].clone())?;
    let fx_key = spec["fx_bank"].as_str().context("fx_bank")?;
    let pel_path = spec["pel_path"].as_str().context("pel_path")?;
    let fx_dir = spec["fx_dir"].as_str().context("fx_dir")?;

    if shared_mesh.is_none() || shared_lmt.is_none() {
        let sk = parse_full_cry_bones(
            &ctx.idx
                .read_bytes(skel_path)
                .map_err(|e| anyhow::anyhow!("read {skel_path}: {e}"))?,
        )?;
        let by_name: HashMap<String, usize> = sk[1..]
            .iter()
            .enumerate()
            .map(|(i, b)| (b.name.clone(), i))
            .collect();
        let mut bones = Vec::with_capacity(sk.len() - 1);
        let mut wpos_gu: Vec<[f32; 3]> = Vec::with_capacity(sk.len() - 1);
        for b in &sk[1..] {
            let wp = cry_to_gu(b.world_pos, SCALE);
            let parent = if b.parent_idx > 0 {
                Some((b.parent_idx - 1) as u8)
            } else {
                None
            };
            let lp = match parent {
                None => wp,
                Some(p) => {
                    let pw = wpos_gu[p as usize];
                    [wp[0] - pw[0], wp[1] - pw[1], wp[2] - pw[2]]
                }
            };
            wpos_gu.push(wp);
            bones.push(Bone {
                parent,
                local: Mat4::from_translation(Vec3::from_array(lp)),
                world: Mat4::from_translation(Vec3::from_array(wp)),
            });
        }

        let mut base_groups = Vec::with_capacity(group_chrs.len());
        for (slot, cpath) in group_chrs.iter().enumerate() {
            let cm = parse_raw_chr_mesh(
                &ctx.idx
                    .read_bytes(cpath)
                    .map_err(|e| anyhow::anyhow!("read {cpath}: {e}"))?,
            )?;
            let mut verts = Vec::with_capacity(cm.positions.len());
            for j in 0..cm.positions.len() {
                let p = cry_to_gu(cm.positions[j], SCALE);
                let n = cry_to_gu(cm.normals[j], 1.0);
                let mut bs = [0u8; 4];
                let mut ws = [0.0f32; 4];
                for k in 0..4 {
                    let w = cm.skin_weights[j][k];
                    ws[k] = w;
                    if w > 0.0 {
                        let bname = &cm.bones[cm.skin_bones[j][k] as usize].name;
                        bs[k] = *by_name.get(bname).unwrap_or(&0) as u8;
                    }
                }
                verts.push(Vertex {
                    position: Vec3::from_array(p),
                    normal: Vec3::from_array(n).normalize_or_zero(),
                    uv: Vec2::from_array(cm.uvs[j]),
                    tangent: Vec3::ZERO,
                    bitangent: Vec3::ZERO,
                    bones: bs,
                    weights: ws,
                });
            }
            let mat_id = u32::from(slot == 1 || slot == 2);
            let mut strip = Vec::new();
            for &(fi, ni, _) in &cm.subsets {
                for t in (0..ni).step_by(3) {
                    if fi + t + 2 < cm.indices.len() {
                        push_tri(
                            &mut strip,
                            cm.indices[fi + t],
                            cm.indices[fi + t + 1],
                            cm.indices[fi + t + 2],
                        );
                    }
                }
            }
            let mut strips = BTreeMap::new();
            strips.insert(mat_id, strip.clone());
            // Groups 1 & 2 get additive wing glow pass on mat 2!
            if slot == 1 || slot == 2 {
                strips.insert(2, strip);
            }
            let mut mg = MeshGroup { vertices: verts, strips };
            compute_tangents(&mut mg);
            base_groups.push(mg);
        }
        // Append 7 rage duplicate groups with material IDs +3 (exact em049-mod/builder/src/main.rs!)
        let mut all_groups = Vec::with_capacity(14);
        for g in &base_groups {
            all_groups.push(MeshGroup {
                vertices: g.vertices.iter().map(|v| Vertex { ..*v }).collect(),
                strips: g.strips.clone(),
            });
        }
        for g in &base_groups {
            let rstrips: BTreeMap<u32, Vec<u16>> =
                g.strips.iter().map(|(&k, v)| (k + 3, v.clone())).collect();
            all_groups.push(MeshGroup {
                vertices: g.vertices.iter().map(|v| Vertex { ..*v }).collect(),
                strips: rstrips,
            });
        }

        let lmt = build_beetle_lmt(
            ctx.idx,
            &sk,
            wings_open,
            wings_close,
            wings_opening,
            &raw_clips,
            &cut_clips,
        )?;
        *shared_mesh = Some((bones, all_groups));
        *shared_lmt = Some(lmt);
    }

    let (bones, meshes) = shared_mesh.as_ref().unwrap();
    let lmt = shared_lmt.as_ref().unwrap().clone();

    let dir = format!(r"enemy\em149\{stem}");
    let mdl = format!(r"{dir}\mod\{stem}");
    let mut assets = vec![Asset {
        name: format!(r"{dir}\mot\{stem}_pose"),
        kind: arc::MOTION,
        data: lmt,
    }];

    let (skin0, wing0) = bake_beetle_body_light(ctx.idx, &body_light[0], ctx.max_tex_dim)?;
    let (skin1, wing1) = bake_beetle_body_light(ctx.idx, &body_light[1], ctx.max_tex_dim)?;
    let (sw, sh, mut sp_rgba) = decode_dds_rgba8(
        &ctx.idx
            .read_bytes(spec_dds)
            .map_err(|e| anyhow::anyhow!("read {spec_dds}: {e}"))?,
    )?;
    for px in sp_rgba.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let spec_ds = downsample_rgba(sw, sh, sp_rgba, ctx.max_tex_dim);

    let mut texnames = Vec::new();
    for (suffix, (tw, th, pixels)) in [
        ("diff", skin0),
        ("spec", spec_ds),
        ("wing_light", wing0),
        ("rage", skin1),
        ("wing_rage", wing1),
    ] {
        let key = format!(r"{dir}\tex\{stem}_{suffix}");
        texnames.push(key.clone());
        assets.push(Asset {
            name: key,
            kind: arc::TEXTURE,
            data: tex::rgba8(tw, th, &pixels)?,
        });
    }

    let names: Vec<String> = ["body", "wing", "glow", "body_r", "wing_r", "glow_r"]
        .iter()
        .map(|n| format!("{stem}_{n}"))
        .collect();
    let mats: Vec<mrl::Material> = names
        .iter()
        .enumerate()
        .map(|(j, name)| mrl::Material {
            name: name.clone(),
            albedo: [0, 0, 2, 3, 3, 4][j],
            cutout: j % 3 != 0,
        })
        .collect();
    let blends = BTreeMap::from([(2, mrl::SkinBlend::AddAlpha), (5, mrl::SkinBlend::AddAlpha)]);
    let mut mat = mrl::encode_skin(tpl_mrl, &texnames, &mats, 1, &blends, None)?;
    mrl::show_backfaces(&mut mat)?;
    assets.push(Asset { name: mdl.clone(), kind: arc::MATERIAL, data: mat });
    assets.push(Asset {
        name: mdl,
        kind: arc::MODEL,
        data: model::encode(bones, meshes, &names)?,
    });

    assets.extend(combat_tables);

    // FX bank (1008 layers)
    let fx_layers = fx_banks.get(fx_key).context("missing em149 fx bank")?;
    let fx_assets = build_fx_bank(
        ctx.idx,
        w00_fx,
        fx_layers,
        pel_path,
        fx_dir,
        ctx.max_tex_dim,
        None,
    )?;
    assets.extend(fx_assets);

    // Audio bank (30 waves)
    let sound_assets =
        build_monster_sound_bank(ctx.idx, sound_path, &sound_waves, fsb_cache, false)?;
    assets.extend(sound_assets);

    arc::encode(&assets)
}

// ---- Aoi Hermitaur Boss Builder (em151_02) ----

#[allow(clippy::too_many_arguments)]
fn build_crab_boss(
    ctx: &MonsterBuildContext<'_>,
    stem: &str,
    spec: &serde_json::Value,
    tpl_mrl: &[u8],
    w00_fx: &[u8],
    fx_banks: &HashMap<String, Vec<FxLayer>>,
    combat_tables: Vec<Asset>,
    fsb_cache: &mut HashMap<String, HashMap<String, (Vec<u8>, u32, u16)>>,
) -> Result<Vec<u8>> {
    let skel_path = spec["skeleton_chr"].as_str().context("skeleton_chr")?;
    let mesh_parts: Vec<CrabMeshPartSpec> = serde_json::from_value(spec["mesh_parts"].clone())?;
    let textures: Vec<CrabTexSpec> = serde_json::from_value(spec["textures"].clone())?;
    let raw_cafs: HashMap<String, String> = serde_json::from_value(spec["raw_cafs"].clone())?;
    let clips: Vec<CrabClipSpec> = serde_json::from_value(spec["clips"].clone())?;
    let sound_path = spec["sound_path"].as_str().context("sound_path")?;
    let sound_waves: Vec<SoundWaveSpec> = serde_json::from_value(spec["sounds"].clone())?;
    let fx_key = spec["fx_bank"].as_str().context("fx_bank")?;
    let pel_path = spec["pel_path"].as_str().context("pel_path")?;
    let fx_dir = spec["fx_dir"].as_str().context("fx_dir")?;

    let sk = parse_full_cry_bones(
        &ctx.idx
            .read_bytes(skel_path)
            .map_err(|e| anyhow::anyhow!("read {skel_path}: {e}"))?,
    )?;
    let by_name: HashMap<String, usize> = sk[1..]
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), i))
        .collect();
    let arm_bones: HashSet<u8> = by_name
        .iter()
        .filter(|(k, _)| k.starts_with("AL") || k.starts_with("AR") || k.starts_with("NUS_A"))
        .map(|(_, &v)| v as u8)
        .collect();

    let mut bones = Vec::with_capacity(sk.len() - 1);
    let mut wpos_gu: Vec<[f32; 3]> = Vec::with_capacity(sk.len() - 1);
    for b in &sk[1..] {
        let wp = cry_to_gu(b.world_pos, SCALE);
        let parent = if b.parent_idx > 0 {
            Some((b.parent_idx - 1) as u8)
        } else {
            None
        };
        let lp = match parent {
            None => wp,
            Some(p) => {
                let pw = wpos_gu[p as usize];
                [wp[0] - pw[0], wp[1] - pw[1], wp[2] - pw[2]]
            }
        };
        wpos_gu.push(wp);
        bones.push(Bone {
            parent,
            local: Mat4::from_translation(Vec3::from_array(lp)),
            world: Mat4::from_translation(Vec3::from_array(wp)),
        });
    }

    // Build material DDS path -> base index map (first non-gold occurrence)
    let mut tex_idx_map: HashMap<String, u32> = HashMap::new();
    for (ti, t) in textures.iter().enumerate() {
        if t.style != "gold_crystal" {
            tex_idx_map.entry(t.dds.to_ascii_lowercase()).or_insert(ti as u32);
        }
    }
    let mut calm_to_gold: HashMap<u32, u32> = HashMap::new();
    for (ti, t) in textures.iter().enumerate() {
        if t.style == "gold_crystal" {
            if let Some(&base_i) = tex_idx_map.get(&t.dds.to_ascii_lowercase()) {
                calm_to_gold.insert(base_i, ti as u32);
            }
        }
    }

    let mut groups: Vec<MeshGroup> = Vec::with_capacity(13);
    for part in &mesh_parts {
        let cm = parse_raw_chr_mesh(
            &ctx.idx
                .read_bytes(&part.chr)
                .map_err(|e| anyhow::anyhow!("read {}: {e}", part.chr))?,
        )?;
        let mut verts = Vec::with_capacity(cm.positions.len());
        let mut hand_verts = HashSet::new();
        for j in 0..cm.positions.len() {
            let p = cry_to_gu(cm.positions[j], SCALE);
            let n = cry_to_gu(cm.normals[j], 1.0);
            let mut bs = [0u8; 4];
            let mut ws = [0.0f32; 4];
            for k in 0..4 {
                let w = cm.skin_weights[j][k];
                ws[k] = w;
                if w > 0.0 {
                    let bname = &cm.bones[cm.skin_bones[j][k] as usize].name;
                    let gi = *by_name.get(bname).unwrap_or(&0) as u8;
                    bs[k] = gi;
                    if arm_bones.contains(&gi) {
                        hand_verts.insert(j as u16);
                    }
                }
            }
            verts.push(Vertex {
                position: Vec3::from_array(p),
                normal: Vec3::from_array(n).normalize_or_zero(),
                uv: Vec2::from_array(cm.uvs[j]),
                tangent: Vec3::ZERO,
                bitangent: Vec3::ZERO,
                bones: bs,
                weights: ws,
            });
        }
        let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
        for &(fi, ni, sub_mat) in &cm.subsets {
            let dds = part
                .sub_mats
                .get(sub_mat as usize)
                .map(String::as_str)
                .unwrap_or("");
            let mat_i = *tex_idx_map.get(&dds.to_ascii_lowercase()).unwrap_or(&0);
            let is_crystal = dds.to_ascii_lowercase().contains("crystal");
            let out = strips.entry(mat_i).or_default();
            let mut backs = Vec::new();
            for t in (0..ni).step_by(3) {
                if fi + t + 2 < cm.indices.len() {
                    let a = cm.indices[fi + t];
                    let b = cm.indices[fi + t + 1];
                    let c = cm.indices[fi + t + 2];
                    push_tri(out, a, b, c);
                    if is_crystal
                        || hand_verts.contains(&a)
                        || hand_verts.contains(&b)
                        || hand_verts.contains(&c)
                    {
                        backs.push((a, c, b));
                    }
                }
            }
            for (a, c, b) in backs {
                push_tri(out, a, c, b);
            }
        }
        let mut mg = MeshGroup { vertices: verts, strips };
        compute_tangents(&mut mg);
        groups.push(mg);
    }

    // Split calm vs gold crystals from group 0 -> groups 7 & 8, plus gold duplicates of groups 1,2,5,6 -> 9..12!
    let mut crys_strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    let mut gold_strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    let mut body_strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    for (m, s) in std::mem::take(&mut groups[0].strips) {
        if let Some(&gm) = calm_to_gold.get(&m) {
            crys_strips.insert(m, s.clone());
            gold_strips.insert(gm, s);
        } else {
            body_strips.insert(m, s);
        }
    }
    groups[0].strips = body_strips;
    let base_verts_clone = |g: &MeshGroup| -> Vec<Vertex> {
        g.vertices.iter().map(|v| Vertex { ..*v }).collect()
    };
    let g7 = MeshGroup { vertices: base_verts_clone(&groups[0]), strips: crys_strips };
    let g8 = MeshGroup { vertices: base_verts_clone(&groups[0]), strips: gold_strips };
    groups.push(g7);
    groups.push(g8);
    for idx_g in [1usize, 2, 5, 6] {
        let g = &groups[idx_g];
        let remapped: BTreeMap<u32, Vec<u16>> = g
            .strips
            .iter()
            .map(|(&m, s)| (*calm_to_gold.get(&m).unwrap_or(&m), s.clone()))
            .collect();
        groups.push(MeshGroup {
            vertices: base_verts_clone(g),
            strips: remapped,
        });
    }

    // Textures & MRL
    let dir = format!(r"enemy\em151\{stem}");
    let mdl = format!(r"{dir}\mod\{stem}");
    let mut assets = Vec::new();
    let mut texnames = Vec::new();
    for (j, ts) in textures.iter().enumerate() {
        let (w, h, mut rgba) = decode_dds_rgba8(
            &ctx.idx
                .read_bytes(&ts.dds)
                .map_err(|e| anyhow::anyhow!("read {}: {e}", ts.dds))?,
        )?;
        match ts.style.as_str() {
            "calm_crystal" => grade_crystal_rgba(&mut rgba, false),
            "gold_crystal" => grade_crystal_rgba(&mut rgba, true),
            _ => {
                for px in rgba.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }
        let (dw, dh, drgba) = downsample_rgba(w, h, rgba, ctx.max_tex_dim);
        let key = format!(r"{dir}\tex\{stem}_{j}");
        texnames.push(key.clone());
        assets.push(Asset {
            name: key,
            kind: arc::TEXTURE,
            data: tex::rgba8(dw, dh, &drgba)?,
        });
    }
    let spec_idx = textures.len() - 1;
    let names: Vec<String> = (0..spec_idx).map(|j| format!("{stem}_mat{j}")).collect();
    let mats: Vec<mrl::Material> = names
        .iter()
        .enumerate()
        .map(|(j, name)| mrl::Material {
            name: name.clone(),
            albedo: j,
            cutout: false,
        })
        .collect();
    let mut mat = mrl::encode_skin(tpl_mrl, &texnames, &mats, spec_idx, &BTreeMap::new(), None)?;
    mrl::show_backfaces(&mut mat)?;
    assets.push(Asset { name: mdl.clone(), kind: arc::MATERIAL, data: mat });
    assets.push(Asset {
        name: mdl,
        kind: arc::MODEL,
        data: model::encode(&bones, &groups, &names)?,
    });

    // LMT v67 (175 clips @ 60Hz)
    let lmt = build_crab_lmt(ctx.idx, &sk, &raw_cafs, &clips)?;
    assets.push(Asset {
        name: format!(r"{dir}\mot\{stem}_pose"),
        kind: arc::MOTION,
        data: lmt,
    });

    assets.extend(combat_tables);

    // FX (23 layers)
    let fx_layers = fx_banks.get(fx_key).context("missing em151_02 fx bank")?;
    let fx_assets = build_fx_bank(
        ctx.idx,
        w00_fx,
        fx_layers,
        pel_path,
        fx_dir,
        ctx.max_tex_dim,
        None,
    )?;
    assets.extend(fx_assets);

    // Audio (86 waves -> multi-group SBKR/SRQR)
    let sound_assets =
        build_monster_sound_bank(ctx.idx, sound_path, &sound_waves, fsb_cache, true)?;
    assets.extend(sound_assets);

    arc::encode(&assets)
}
