//! Pure-Rust zero-asset MHGU Switch custom Weapon & Armor ARC builder for ALL 185 gear archives
//! (`arc/mhol/{est,cal,arb,nby,nbyr,kdx}/*.arc`).
//!
//! Reads MHOL `.chr` (including female `hfur` `RopeEntAttach` head meshes) & `.dds` directly from
//! the user's local MHOL client archives (`ClientIndex`), reads donor GU bone rigs directly from
//! the user's local GU `romfs/nativeNX/arc/{weapon,player}/...`, applies exact A-pose -> T-pose
//! vertex retargeting (`armor_vertex` / `prop_vertex`), and enforces ALL GU player skin-tone
//! calibration rules (`ch=4`, `0x1c76e57d=0xa826a57e`, `RS=0x108cf1c2`, `CB2 rim=0`, RGB
//! calibration, black UV margin fill, `alpha=255`).
use crate::cry_anim::{FullCryBone, q_rot};
use crate::cry_convert::patch_player_skin_mrl;
use crate::cry_fx::downsample_rgba;
use crate::cry_monster::{compute_tangents, parse_raw_chr_mesh};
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

#[derive(Debug, Deserialize)]
struct HfurSpec {
    bone: String,
    chr: String,
}

#[derive(Debug, Deserialize)]
struct GearSourceSpec {
    sub: bool,
    chr: String,
    #[serde(default)]
    hfur: Vec<HfurSpec>,
}

#[derive(Debug, Deserialize)]
struct GearMatSpec {
    dds: String,
    cutout: bool,
    #[serde(default)]
    alpha_test: f32,
    #[serde(default)]
    skin: bool,
}

#[derive(Debug, Deserialize)]
struct GearModelSpec {
    key: String,
    rig_arc: String,
    rig_sub: bool,
    weapon_kind: Option<u8>,
    sources: Vec<GearSourceSpec>,
    materials: Vec<Option<GearMatSpec>>,
}

#[derive(Debug, Deserialize)]
struct GearPackSpec {
    module: String,
    archive: String,
    models: Vec<GearModelSpec>,
}

#[derive(Clone)]
struct DonorJoint {
    tag: u8,
    parent: u8,
    matrix: [f32; 16],
}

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

fn load_donor_rig(
    gu_romfs_nx: &Path,
    rig_arc: &str,
    rig_sub: bool,
    cache: &mut HashMap<(String, bool), Vec<DonorJoint>>,
) -> Result<Vec<DonorJoint>> {
    let key = (rig_arc.to_string(), rig_sub);
    if let Some(j) = cache.get(&key) {
        return Ok(j.clone());
    }
    let raw = fs::read(gu_romfs_nx.join(rig_arc))
        .with_context(|| format!("read donor rig {rig_arc}"))?;
    let mods: Vec<Vec<u8>> = arc::entries(&raw)?
        .into_iter()
        .filter(|e| e.kind == arc::MODEL)
        .map(|e| e.unpack())
        .collect::<Result<Vec<_>>>()?;
    let idx = usize::from(rig_sub).min(mods.len().saturating_sub(1));
    let native = mods.get(idx).with_context(|| format!("no MOD in {rig_arc}"))?;
    let n = u16_le(native, 6) as usize;
    let start = u32_le(native, 36) as usize;
    let mut joints = Vec::with_capacity(n);
    for i in 0..n {
        let tag = native[start + 24 * i];
        let parent = native[start + 24 * i + 1];
        let mut mat = [0.0f32; 16];
        for k in 0..16 {
            mat[k] = f32_le(native, start + 24 * n + 64 * i + k * 4);
        }
        joints.push(DonorJoint { tag, parent, matrix: mat });
    }
    cache.insert(key, joints.clone());
    Ok(joints)
}

fn armor_bone_tag(name: &str) -> u8 {
    match name {
        "Bip01 Pelvis" => 0,
        "Bip01 Spine" => 1,
        "Bip01 Spine1" => 2,
        "Bip01 Neck" => 3,
        "Bip01 Head" => 4,
        "Bip01 L Clavicle" => 5,
        "Bip01 L UpperArm" => 6,
        "Bip01 L ForeArm" => 7,
        "Bip01 L Hand" => 8,
        "Bip01 R Clavicle" => 9,
        "Bip01 R UpperArm" => 10,
        "Bip01 R ForeArm" => 11,
        "Bip01 R Hand" => 12,
        "FL00" => 14,
        "FL01" => 15,
        "FL02" => 16,
        "FR00" => 17,
        "FR01" => 18,
        "FR02" => 19,
        _ => 0,
    }
}

/// Exact port of `gear_models.py:armor_vertex` (MHOL 45-degree A-pose -> GU T-pose).
fn armor_vertex(
    p: [f32; 3],
    normal: [f32; 3],
    weights: &[(usize, f32)],
    joints: &HashMap<u8, (u8, [f32; 3])>,
    src_bones: &[FullCryBone],
) -> ([f32; 3], [f32; 3], BTreeMap<u8, f32>) {
    let mut pos = [0.0f32; 3];
    let mut n = [0.0f32; 3];
    let mut mix: BTreeMap<u8, f32> = BTreeMap::new();
    let pelvis = src_bones
        .iter()
        .find(|b| b.name == "Bip01 Pelvis")
        .unwrap_or(&src_bones[0]);

    for &(idx, w) in weights {
        let mut b = src_bones.get(idx).unwrap_or(pelvis);
        let mut name = b.name.as_str();
        if name.starts_with("Rope") {
            name = "Bip01 Pelvis";
            b = pelvis;
        }
        let tag = armor_bone_tag(name);
        let &(local, target) = joints.get(&tag).unwrap_or_else(|| joints.get(&0).unwrap());
        *mix.entry(local).or_insert(0.0) += w;
        let mut x = p[0] - b.world_pos[0] * 100.0;
        let mut y = p[1] - b.world_pos[1] * 100.0;
        let mut z = p[2] - b.world_pos[2] * 100.0;
        let (mut nx, mut ny, mut nz) = (normal[0], normal[1], normal[2]);
        // Cry -> GU axes: (-x, z, y)
        (x, y, z) = (-x, z, y);
        (nx, ny, nz) = (-nx, nz, ny);
        if matches!(tag, 6 | 7 | 8 | 10 | 11 | 12) {
            let sign = if tag < 9 { 1.0f32 } else { -1.0f32 };
            let c = 0.707_106_78f32;
            (x, y) = ((x - sign * y) * c, (sign * x + y) * c);
            (nx, ny) = ((nx - sign * ny) * c, (sign * nx + ny) * c);
        }
        pos[0] += (target[0] + x) * w;
        pos[1] += (target[1] + y) * w;
        pos[2] += (target[2] + z) * w;
        n[0] += nx * w;
        n[1] += ny * w;
        n[2] += nz * w;
    }
    (pos, n, mix)
}

/// Exact port of `gear_models.py:prop_vertex`.
fn prop_vertex(
    p: [f32; 3],
    n: [f32; 3],
    bone_name: &str,
    w: u8,
    sub: bool,
    joints: &HashMap<u8, (u8, [f32; 3])>,
) -> ([f32; 3], [f32; 3], u8) {
    let [x, y, z] = p;
    let [a, b, c] = n;
    let mut tag = 0u8;
    let (scale, xyz, normal) = if sub && matches!(w, 1 | 3 | 9) {
        let s = match w {
            1 => 0.65,
            3 => 0.78,
            _ => 0.75,
        };
        (s, [x, z, -y], [a, c, -b])
    } else if sub && w == 10 {
        (1.0, [x, y, z], [a, b, c])
    } else if w == 10 {
        (0.84, [x, z, -y], [a, c, -b])
    } else if w == 6 {
        (1.25, [x, z + 32.0, -y + 8.0], [a, c, -b])
    } else {
        let s = match w {
            0 => 0.92,
            1 => 0.79,
            2 => 0.83,
            3 => 0.90,
            7 => 0.98,
            8 => 0.86,
            9 => 0.83,
            11 => 1.09,
            12 => 0.96,
            _ => 1.0,
        };
        if w == 7 && sub {
            tag = 1;
        } else if w == 8 {
            tag = match bone_name {
                "NUS_null02" => 2,
                "NUS_null03" => 3,
                _ => 0,
            };
        } else if w == 9 && bone_name == "NUS_null01" {
            tag = 1;
        }
        (s, [x, z, -y], [a, c, -b])
    };
    let local = joints
        .get(&tag)
        .or_else(|| joints.get(&0))
        .map(|&(l, _)| l)
        .unwrap_or(0);
    (
        [xyz[0] * scale, xyz[1] * scale, xyz[2] * scale],
        normal,
        local,
    )
}

/// Exact port of `gear.rs:preprocess_gear_rgba` (GU skin RGB calibration, UV black-margin fill,
/// forced `alpha=255` mipmap safety, low-alpha cutout remap).
fn preprocess_gear_rgba(img: &GearMatSpec, rgba: &mut [u8]) {
    if img.skin {
        let is_female = img.dds.to_ascii_lowercase().contains("f_body_diff");
        let (scale, fill) = if is_female {
            ([1.094f32, 1.030, 0.845], [199u8, 149, 108])
        } else {
            ([1.253f32, 1.282, 1.119], [196u8, 145, 107])
        };
        for px in rgba.chunks_exact_mut(4) {
            if px[0] < 30 && px[1] < 30 && px[2] < 30 {
                px[0] = fill[0];
                px[1] = fill[1];
                px[2] = fill[2];
            } else {
                px[0] = (px[0] as f32 * scale[0]).round().clamp(0.0, 255.0) as u8;
                px[1] = (px[1] as f32 * scale[1]).round().clamp(0.0, 255.0) as u8;
                px[2] = (px[2] as f32 * scale[2]).round().clamp(0.0, 255.0) as u8;
            }
            px[3] = 255;
        }
    } else if !img.cutout {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    } else if img.alpha_test > 0.0 && img.alpha_test < 0.45 {
        let thresh = (img.alpha_test * 255.0).round().clamp(1.0, 127.0) as u32;
        for px in rgba.chunks_exact_mut(4) {
            let a = u32::from(px[3]);
            px[3] = if a < thresh {
                ((a * 100) / thresh) as u8
            } else {
                (144 + ((a - thresh) * 111) / (255 - thresh).max(1)) as u8
            };
        }
    }
}

/// Build ALL selected custom Weapon & Armor ARCs (`arc/mhol/{est,cal,arb,nby,nbyr,kdx}/*.arc`)
/// directly from `ClientIndex` + GU `romfs` donor bone rigs.
pub fn build_gear_for_modules(
    idx: &ClientIndex,
    recipes_dir: &Path,
    gu_romfs_nx: &Path,
    dst_nx: &Path,
    selected_modules: &[String],
    max_tex_dim: u32,
    log: &mut dyn FnMut(String),
) -> Result<usize> {
    let raw_z = fs::read(recipes_dir.join("gear_builds.json.z"))
        .context("read recipes/gear_builds.json.z")?;
    let mut dec = ZlibDecoder::new(&raw_z[..]);
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw)?;
    let packs: Vec<GearPackSpec> = serde_json::from_slice(&raw)?;

    let w00_005 = fs::read(gu_romfs_nx.join("arc/weapon/w00/005.arc"))
        .context("missing GU arc/weapon/w00/005.arc")?;
    let tpl_mrl = arc::entries(&w00_005)?
        .into_iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"weapon\w00\two005\two005")
        .context("missing material template in w00/005.arc")?
        .unpack()?;

    let mod_set: HashSet<&str> = selected_modules.iter().map(String::as_str).collect();
    let mut rig_cache: HashMap<(String, bool), Vec<DonorJoint>> = HashMap::new();
    let mut built = 0usize;

    for pack in &packs {
        if !mod_set.contains(pack.module.as_str()) {
            continue;
        }
        let mut assets = Vec::new();
        let mut tex_cache: BTreeMap<(String, bool, bool, u32), String> = BTreeMap::new();
        let spec_key = format!(r"{}\sp", pack.archive);
        assets.push(Asset {
            name: spec_key.clone(),
            kind: arc::TEXTURE,
            data: tex::rgba8(4, 4, &[12u8, 12, 12, 255].repeat(16))?,
        });

        for m in &pack.models {
            let rig = load_donor_rig(gu_romfs_nx, &m.rig_arc, m.rig_sub, &mut rig_cache)?;
            let mut joints: HashMap<u8, (u8, [f32; 3])> = HashMap::new();
            let mut coords: Vec<[f32; 3]> = Vec::with_capacity(rig.len());
            for (j, b) in rig.iter().enumerate() {
                let mut v = [b.matrix[12], b.matrix[13], b.matrix[14]];
                if b.parent != 255 && (b.parent as usize) < coords.len() {
                    let pv = coords[b.parent as usize];
                    v = [v[0] + pv[0], v[1] + pv[1], v[2] + pv[2]];
                }
                coords.push(v);
                joints.insert(b.tag, (j as u8, v));
            }

            let mut vertices: Vec<Vertex> = Vec::new();
            let mut tris_by_mat: BTreeMap<usize, Vec<u16>> = BTreeMap::new();

            for src in &m.sources {
                if src.sub && m.sources.len() > 1 && !idx.has_asset(&src.chr) {
                    // Optional secondary sheath/scabbard absent in some retail client builds
                    continue;
                }
                let raw_chr = idx
                    .read_bytes(&src.chr)
                    .map_err(|e| anyhow::anyhow!("read gear CHR {}: {e}", src.chr))?;
                let cm = parse_raw_chr_mesh(&raw_chr)?;

                // Skip dummy 4-8 vert placeholder when an hfur attachment carries actual helmet mesh
                if !( !src.hfur.is_empty() && cm.positions.len() <= 8 ) {
                    let base = vertices.len() as u16;
                    for j in 0..cm.positions.len() {
                        let pt = [
                            cm.positions[j][0] * 100.0,
                            cm.positions[j][1] * 100.0,
                            cm.positions[j][2] * 100.0,
                        ];
                        let nrm = cm.normals[j];
                        let uv = cm.uvs[j];
                        let (out_p, out_n, bs, ws) = if let Some(w_kind) = m.weapon_kind {
                            let b0 = cm.skin_bones[j][0] as usize;
                            let bname = cm
                                .bones
                                .get(b0)
                                .map(|b| b.name.as_str())
                                .unwrap_or("");
                            let (pp, nn, loc) = prop_vertex(pt, nrm, bname, w_kind, src.sub, &joints);
                            (pp, nn, [loc, 0, 0, 0], [1.0f32, 0.0, 0.0, 0.0])
                        } else {
                            let mut wts = Vec::with_capacity(4);
                            for k in 0..4 {
                                if cm.skin_weights[j][k] > 1e-6 {
                                    wts.push((cm.skin_bones[j][k] as usize, cm.skin_weights[j][k]));
                                }
                            }
                            if wts.is_empty() {
                                wts.push((0, 1.0));
                            }
                            let (pp, nn, mix) = armor_vertex(pt, nrm, &wts, &joints, &cm.bones);
                            let mut pairs: Vec<(u8, f32)> = mix.into_iter().collect();
                            pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
                            pairs.truncate(4);
                            let total: f32 = pairs.iter().map(|x| x.1).sum::<f32>().max(1e-6);
                            let mut bs = [0u8; 4];
                            let mut ws = [0.0f32; 4];
                            for (k, (bi, wi)) in pairs.into_iter().enumerate() {
                                bs[k] = bi;
                                ws[k] = wi / total;
                            }
                            (pp, nn, bs, ws)
                        };
                        vertices.push(Vertex {
                            position: Vec3::from_array(out_p),
                            normal: Vec3::from_array(out_n).normalize_or_zero(),
                            uv: Vec2::from_array(uv),
                            tangent: Vec3::ZERO,
                            bitangent: Vec3::ZERO,
                            bones: bs,
                            weights: ws,
                        });
                    }
                    for &(fi, ni, raw_mat) in &cm.subsets {
                        let mat_i = if m.materials.len() == 1 {
                            0usize
                        } else {
                            (raw_mat as usize).min(m.materials.len().saturating_sub(1))
                        };
                        if m.materials.get(mat_i).and_then(|x| x.as_ref()).is_none() {
                            continue;
                        }
                        let dst = tris_by_mat.entry(mat_i).or_default();
                        for t in (0..ni).step_by(3) {
                            if fi + t + 2 < cm.indices.len() {
                                if !dst.is_empty() {
                                    dst.push(u16::MAX);
                                }
                                dst.push(base + cm.indices[fi + t]);
                                dst.push(base + cm.indices[fi + t + 1]);
                                dst.push(base + cm.indices[fi + t + 2]);
                            }
                        }
                    }
                }

                // Merge RopeEntAttach `hfur` meshes transformed from attach bone local space!
                for hf in &src.hfur {
                    let host_idx = cm
                        .bones
                        .iter()
                        .position(|b| b.name == hf.bone)
                        .unwrap_or(0);
                    let host_b = &cm.bones[host_idx];
                    let hraw = idx
                        .read_bytes(&hf.chr)
                        .map_err(|e| anyhow::anyhow!("read hfur CHR {}: {e}", hf.chr))?;
                    let hcm = parse_raw_chr_mesh(&hraw)?;
                    let base = vertices.len() as u16;
                    for j in 0..hcm.positions.len() {
                        let rp = q_rot(host_b.world_rot, hcm.positions[j]);
                        let rn = q_rot(host_b.world_rot, hcm.normals[j]);
                        let wp = [
                            (rp[0] + host_b.world_pos[0]) * 100.0,
                            (rp[1] + host_b.world_pos[1]) * 100.0,
                            (rp[2] + host_b.world_pos[2]) * 100.0,
                        ];
                        let (pp, nn, mix) =
                            armor_vertex(wp, rn, &[(host_idx, 1.0)], &joints, &cm.bones);
                        let mut pairs: Vec<(u8, f32)> = mix.into_iter().collect();
                        pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
                        pairs.truncate(4);
                        let total: f32 = pairs.iter().map(|x| x.1).sum::<f32>().max(1e-6);
                        let mut bs = [0u8; 4];
                        let mut ws = [0.0f32; 4];
                        for (k, (bi, wi)) in pairs.into_iter().enumerate() {
                            bs[k] = bi;
                            ws[k] = wi / total;
                        }
                        vertices.push(Vertex {
                            position: Vec3::from_array(pp),
                            normal: Vec3::from_array(nn).normalize_or_zero(),
                            uv: Vec2::from_array(hcm.uvs[j]),
                            tangent: Vec3::ZERO,
                            bitangent: Vec3::ZERO,
                            bones: bs,
                            weights: ws,
                        });
                    }
                    for &(fi, ni, raw_mat) in &hcm.subsets {
                        let mat_i = if m.materials.len() == 1 {
                            0usize
                        } else {
                            (raw_mat as usize).min(m.materials.len().saturating_sub(1))
                        };
                        if m.materials.get(mat_i).and_then(|x| x.as_ref()).is_none() {
                            continue;
                        }
                        let dst = tris_by_mat.entry(mat_i).or_default();
                        for t in (0..ni).step_by(3) {
                            if fi + t + 2 < hcm.indices.len() {
                                if !dst.is_empty() {
                                    dst.push(u16::MAX);
                                }
                                dst.push(base + hcm.indices[fi + t]);
                                dst.push(base + hcm.indices[fi + t + 1]);
                                dst.push(base + hcm.indices[fi + t + 2]);
                            }
                        }
                    }
                }
            }

            // Remap active material indices compactly 0..k
            let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
            let mut tex_names = Vec::new();
            let mut materials = Vec::new();
            let mut mat_names = Vec::new();
            let mut skin_flags = Vec::new();

            for (compact_i, (orig_mat, strip)) in tris_by_mat.into_iter().enumerate() {
                let img = m.materials[orig_mat]
                    .as_ref()
                    .context("referenced empty material slot")?;
                let ckey = (
                    img.dds.to_ascii_lowercase(),
                    img.skin,
                    img.cutout,
                    (img.alpha_test * 1000.0).round() as u32,
                );
                if !tex_cache.contains_key(&ckey) {
                    let tid = tex_cache.len();
                    let dds_raw = idx
                        .read_bytes(&img.dds)
                        .map_err(|e| anyhow::anyhow!("read gear DDS {}: {e}", img.dds))?;
                    let (w, h, mut rgba) = decode_dds_rgba8(&dds_raw)
                        .with_context(|| format!("decode gear DDS {}", img.dds))?;
                    preprocess_gear_rgba(img, &mut rgba);
                    let (dw, dh, mut drgba) = downsample_rgba(w, h, rgba, max_tex_dim);
                    if img.skin {
                        // Ensure downsample never drops alpha below 255 on skin textures
                        for px in drgba.chunks_exact_mut(4) {
                            px[3] = 255;
                        }
                    }
                    let tkey = format!(r"{}\t{tid}", pack.archive);
                    tex_cache.insert(ckey.clone(), tkey.clone());
                    assets.push(Asset {
                        name: tkey,
                        kind: arc::TEXTURE,
                        data: tex::rgba8(dw, dh, &drgba)?,
                    });
                }
                let mname = format!("mhol_g{:02}_{compact_i}", assets.len());
                tex_names.push(tex_cache[&ckey].clone());
                mat_names.push(mname.clone());
                materials.push(mrl::Material {
                    name: mname,
                    albedo: compact_i,
                    cutout: img.cutout,
                });
                skin_flags.push(img.skin);
                strips.insert(compact_i as u32, strip);
            }
            ensure!(!materials.is_empty(), "empty gear mesh for {}", m.key);

            tex_names.push(spec_key.clone());
            let mut mrl_data = mrl::encode(&tpl_mrl, &tex_names, &materials, materials.len())?;
            mrl::show_backfaces(&mut mrl_data)?;
            patch_player_skin_mrl(&mut mrl_data, &skin_flags)?;

            let mut bones: Vec<Bone> = Vec::with_capacity(rig.len());
            let mut tags: Vec<u8> = Vec::with_capacity(rig.len());
            for j in &rig {
                let local = Mat4::from_cols_array(&j.matrix);
                let parent = (j.parent != 255).then_some(j.parent);
                let world = parent.map_or(local, |p| bones[p as usize].world * local);
                bones.push(Bone { parent, local, world });
                tags.push(j.tag);
            }
            let mut mg = MeshGroup { vertices, strips };
            compute_tangents(&mut mg);
            let mod_data = model::encode_with_ids(&bones, &[mg], &mat_names, &tags)?;

            assets.push(Asset {
                name: m.key.clone(),
                kind: arc::MATERIAL,
                data: mrl_data,
            });
            assets.push(Asset {
                name: m.key.clone(),
                kind: arc::MODEL,
                data: mod_data,
            });
        }

        let rel_path = pack.archive.replace('\\', "/");
        let dst_path = dst_nx.join("arc").join(format!("{rel_path}.arc"));
        if let Some(p) = dst_path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(&dst_path, arc::encode(&assets)?)?;
        built += 1;
        if built % 30 == 0 {
            log(format!("Built {built} custom weapon & armor ARCs..."));
        }
    }

    log(format!("Built all {built} custom weapon & armor ARCs (with GU ch=4 skin calibration)."));
    Ok(built)
}
