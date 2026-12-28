//! Unified zero-asset MHGU Switch FX builder (`PEL` + `EFL` + `MOD` + `MRL` + `TEX`)
//! for Estrellian (`em113_00/02/04`), Lightenna/Poikilos (`em149_00/01` + `em149_fx.arc`),
//! Gonngenn Hermitaur (`em151_02` + `em151_fx.arc`), and Arbiter Soul (`arb_soul.arc`).
//!
//! Reads ALL particle textures (`.dds`) and 3D particle meshes (`.cgf`) directly from the
//! user's local MHOL client archives (`ClientIndex`), and ALL native GU world/roar proofs
//! directly from the user's local GU `romfs/nativeNX/arc/{player/quest/w00.arc, enemy/em007_00.arc}`.
use crate::cry_convert::inspect_cry_chunks;
use crate::mt_retarget::decode_dds_rgba8;
use crate::pak::ClientIndex;
use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, MeshGroup, Vertex},
    mrl, tex,
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub const PEL: u32 = 0x5A52_5C16;
pub const EFL: u32 = 0x6D5A_E854;

#[derive(Debug, Clone, Deserialize)]
pub struct GeoRef {
    pub kind: String, // "cgf" or "wing_light"
    #[serde(default)]
    pub path: String,
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default)]
    pub center_xyz: bool,
    #[serde(default)]
    pub double_sided: bool,
    #[serde(default)]
    pub group: usize,
    #[serde(default)]
    pub material: u32,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct FxLayer {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub additive: bool,
    #[serde(default)]
    pub file: String,
    pub offset: [f32; 3],
    pub angles: [f32; 3],
    pub life: u32,
    #[serde(default)]
    pub rise: Vec<f32>,
    #[serde(default)]
    pub spin: f32,
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default)]
    pub random: [f32; 3],
    #[serde(default)]
    pub scales: Vec<[f32; 3]>,
    #[serde(default)]
    pub bursts: u32,
    #[serde(default)]
    pub interval: u32,
    #[serde(default)]
    pub scroll: [f32; 2],
    #[serde(default)]
    pub wrap: bool,
    #[serde(default)]
    pub fps: f32,
    #[serde(default)]
    pub cycle: bool,
    #[serde(default)]
    pub delay: u32,
    #[serde(default = "default_count")]
    pub count: u16,
    #[serde(default)]
    pub spread: f32,
    #[serde(default)]
    pub spread_axes: Option<[f32; 3]>,
    #[serde(default)]
    pub terrain: bool,
    pub grid: [u32; 3],
    #[serde(default)]
    pub uv_step: u32,
    #[serde(default)]
    pub crystal_grade: bool,
    pub keys: Vec<(u32, f32, [u8; 4])>,
    #[serde(default)]
    pub geo_ref: Option<GeoRef>,
}

fn default_count() -> u16 {
    1
}

#[derive(Clone, Copy)]
enum ButterflyPart {
    Body,
    LeftWing,
    RightWing,
}

#[inline]
fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
#[inline]
fn put(bytes: &mut [u8], offset: usize, n: u32) {
    bytes[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
}
#[inline]
fn short(bytes: &mut [u8], offset: usize, n: u16) {
    bytes[offset..offset + 2].copy_from_slice(&n.to_le_bytes());
}
#[inline]
fn f32_le(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
#[inline]
fn u16_le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
#[inline]
fn u32_le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn downsample_rgba(w: u32, h: u32, rgba: Vec<u8>, max_dim: u32) -> (u32, u32, Vec<u8>) {
    let mut cw = w;
    let mut ch = h;
    let mut buf = rgba;
    while cw.max(ch) > max_dim && cw >= 8 && ch >= 8 {
        let nw = (cw / 2).max(4);
        let nh = (ch / 2).max(4);
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0u32; 4];
                for dy in 0..2 {
                    let sy = (y * 2 + dy).min(ch - 1);
                    for dx in 0..2 {
                        let sx = (x * 2 + dx).min(cw - 1);
                        let o = ((sy * cw + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += buf[o + c] as u32;
                        }
                    }
                }
                let d = ((y * nw + x) * 4) as usize;
                for c in 0..4 {
                    next[d + c] = (acc[c] / 4) as u8;
                }
            }
        }
        cw = nw;
        ch = nh;
        buf = next;
    }
    (cw, ch, buf)
}

pub fn grade_crystal_rgba(rgba: &mut [u8], gold_tips: bool) {
    for p in rgba.chunks_exact_mut(4) {
        let orig_a = p[3] as f32 / 255.0;
        let r = p[0] as f32 / 255.0;
        let g = p[1] as f32 / 255.0;
        let b = p[2] as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let mut h = if delta < 1e-6 {
            0.0
        } else if (max - r).abs() < 1e-6 {
            60.0 * (((g - b) / delta).rem_euclid(6.0))
        } else if (max - g).abs() < 1e-6 {
            60.0 * (((b - r) / delta) + 2.0)
        } else {
            60.0 * (((r - g) / delta) + 4.0)
        };
        if h < 0.0 {
            h += 360.0;
        }
        let s = if max > 1e-6 { delta / max } else { 0.0 };
        let v = max;
        let s2 = (s * 1.48).min(1.0);
        let v2 = (v * 0.88).clamp(0.0, 1.0);
        let c = v2 * s2;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v2 - c;
        let (r1, g1, b1) = match (h as i32 / 60).rem_euclid(6) {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let mut nr = (r1 + m).clamp(0.0, 1.0);
        let mut ng = (g1 + m).clamp(0.0, 1.0);
        let mut nb = (b1 + m).clamp(0.0, 1.0);
        if gold_tips {
            let warmth = ((r - b - 0.18) / 0.40).clamp(0.0, 1.0);
            let green_tip = ((g - 0.24) / 0.36).clamp(0.0, 1.0);
            let bright_tip = ((v - 0.38) / 0.42).clamp(0.0, 1.0);
            let ratio_ok = if r > 1e-4 {
                (((g / r) - 0.42) / 0.28).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let tip = (warmth * green_tip * ratio_ok * (0.40 + 0.60 * bright_tip))
                .powf(1.15)
                .clamp(0.0, 1.0);
            let glow = (tip * 1.15).clamp(0.0, 0.92);
            nr = (nr + (1.00 - nr) * glow * 0.95).clamp(0.0, 1.0);
            ng = (ng + (0.95 - ng) * glow * 0.90).clamp(0.0, 1.0);
            nb = (nb + (0.36 - nb) * glow * 0.65).clamp(0.0, 1.0);
        } else if orig_a > 0.35 {
            let g_amt = ((orig_a - 0.35) / 0.65).clamp(0.0, 1.0) * 0.18;
            nr = (nr + 0.92 * g_amt).min(1.0);
            ng = (ng + 0.52 * g_amt).min(1.0);
            nb = (nb + 0.18 * g_amt).min(1.0);
        }
        p[0] = (nr * 255.0).round() as u8;
        p[1] = (ng * 255.0).round() as u8;
        p[2] = (nb * 255.0).round() as u8;
        p[3] = 255;
    }
}

fn proof(archive: &[u8]) -> Result<[u8; 160]> {
    let bytes = arc::entries(archive)?
        .into_iter()
        .find(|e| e.kind == PEL && e.name == r"effect\pel\pl\w00_000")
        .context("missing native world PEL in w00.arc")?
        .unpack()?;
    ensure!(bytes.starts_with(b"PEL\0\x0f\0\0\0"));
    let mut tail = &bytes[8..];
    for _ in 0..3 {
        let count = u32::from_le_bytes(tail.first_chunk().copied().context("PEL count")?);
        tail = &tail[4..];
        for _ in 0..count {
            let (&len, rest) = tail.split_first().context("PEL path")?;
            let (name, rest) = rest
                .split_at_checked(len as usize)
                .context("PEL path length")?;
            let (&len, rest) = rest.split_first().context("PEL script")?;
            let row = rest.get(len as usize..).context("PEL script length")?;
            let mut data: [u8; 160] = row.first_chunk().copied().context("PEL proof")?;
            tail = &row[160..];
            if name == br"effect\pl\w00\w00_000"
                && data[61] == 0
                && data[72..76] == 1u32.to_le_bytes()
            {
                data[..32].fill(0);
                for axis in data[32..44].chunks_exact_mut(4) {
                    axis.copy_from_slice(&1f32.to_le_bytes());
                }
                data[54] = 0;
                data[56] = 2;
                data[58] = 0;
                return Ok(data);
            }
        }
    }
    anyhow::bail!("world proof not found in w00.arc")
}

fn block(dir: &mut Vec<u8>, slot: usize, kind: u32, bytes: &[u8]) {
    dir.resize(dir.len().next_multiple_of(16), 0);
    let pos = dir.len() as u32;
    put(dir, slot, if slot == 16 { pos } else { pos << 8 | kind });
    dir.extend(bytes);
}

fn random_curve(model: &mut Vec<u8>, field: usize, keys: &[(u32, [f32; 3])], random: [f32; 3]) {
    let off = model.len() as u16;
    short(model, field, off);
    model.extend((keys.len() as u32).to_le_bytes());
    for &(t, v) in keys {
        model.extend(t.to_le_bytes());
        for (x, r) in v.into_iter().zip(random) {
            model.extend((x - r).to_le_bytes());
            model.extend((2.0 * r).to_le_bytes());
        }
    }
}

fn curve(model: &mut Vec<u8>, field: usize, keys: &[(u32, [f32; 3])]) {
    random_curve(model, field, keys, [0.0; 3]);
}

fn animate_uv(model: &mut Vec<u8>, layer: &FxLayer) {
    let [cols, rows, tiles] = layer.grid;
    if tiles <= 1 && layer.scroll == [0.0; 2] {
        return;
    }
    let mut uv = [0u8; 64];
    put(&mut uv, 32, 1f32.to_bits());
    for axis in 0..2 {
        if tiles <= 1 {
            put(&mut uv, 16 + axis * 8, (layer.scroll[axis] / 60.0).to_bits());
            continue;
        }
        let steps = if layer.fps > 0.0 {
            layer.life.min(254)
        } else if layer.uv_step > 0 {
            layer.life.div_ceil(layer.uv_step).min(254)
        } else {
            tiles.min(layer.life).min(254)
        }
        .max(1);
        put(&mut uv, 48 + axis * 4, model.len() as u32);
        model.extend((0x1800_0000 | steps).to_le_bytes());
        for i in 0..steps {
            let tile = if layer.fps > 0.0 {
                let step = (i as f32 * layer.fps / 60.0) as u32;
                if layer.cycle {
                    step % tiles
                } else {
                    step.min(tiles - 1)
                }
            } else if layer.uv_step > 0 {
                i % tiles
            } else {
                i * tiles / steps
            };
            let value = if axis == 0 {
                (tile % cols.max(1)) as f32 / cols.max(1) as f32
            } else {
                (tile / cols.max(1)) as f32 / rows.max(1) as f32
            };
            model.extend((i * layer.life / steps).to_le_bytes());
            model.extend(value.to_le_bytes());
            model.extend([0u8; 4]);
        }
    }
    let offset = model.len() as u16;
    short(model, 308, offset);
    model.extend(uv);
}

fn emitter(
    template: &[u8],
    path: &str,
    layer: Option<&FxLayer>,
    butterfly: Option<ButterflyPart>,
    force_alpha_blend: bool,
) -> Result<Vec<u8>> {
    ensure!(template.starts_with(b"EFL\0\x06\x03\x12\x20") && template.len() >= 68);
    let data = &template[48..];
    let c = (word(data, 0) >> 8) as usize;
    let m = (word(data, 4) >> 8) as usize;
    let j = word(data, 16 * (word(template, 16) as u16 as usize)) as usize;
    ensure!(word(data, 4) & 255 == 5 && m + 320 <= data.len());
    let mut common = data.get(c..c + 192).context("generator")?.to_vec();
    let mut joint = data.get(j..j + 112).context("joint")?.to_vec();
    common[8] |= 4;
    short(&mut common, 12, 1);
    for (i, value) in [1u32, 1, 1, 0].into_iter().enumerate() {
        put(&mut common, 72 + i * 4, value);
    }
    common[96..121].fill(0);
    joint[32..44].fill(0);
    if let Some(l) = layer {
        let life = l.life.max(1);
        let interval = l.interval.max(1);
        let bursts = l.bursts.max(1);
        let max_live = ((life.div_ceil(interval) + 1).min(bursts) * u32::from(l.count.max(1)))
            .min(u16::MAX as u32);
        short(&mut common, 12, max_live as u16);
        put(&mut common, 72, l.count.max(1) as u32);
        put(&mut common, 76, bursts);
        put(&mut common, 84, interval - 1);
        common[120] = u8::from(l.spread > 0.0);
        for i in 0..3 {
            let spread = l
                .spread_axes
                .unwrap_or([l.spread, l.spread * 0.25, l.spread])[i];
            put(&mut common, 96 + 8 * i, spread.to_bits());
            put(&mut joint, 32 + i * 4, l.offset[i].to_bits());
        }
        put(&mut joint, 100, l.delay);
    }
    let camera = layer.is_some_and(|l| !l.terrain && l.geo_ref.is_none());
    let mut model = vec![0u8; 320];
    let blend = if !force_alpha_blend && layer.is_some_and(|l| l.additive) {
        0u32
    } else {
        1u32
    };
    put(&mut model, 0, (word(data, m) & 0x00FF_FFFF) | (blend << 24));
    for off in [28, 32, 40] {
        put(&mut model, off, 1f32.to_bits());
    }
    model[80..80 + path.len()].copy_from_slice(path.as_bytes());
    put(&mut model, 256, if camera { 0x160 } else { 0x60 });
    if camera {
        let flags = (word(&joint, 0) & !0xF000) | 0x2000;
        put(&mut joint, 0, flags);
    }
    let (duration, colors): (u32, Vec<(u32, [u8; 4])>) = if let Some(l) = layer {
        let life = l.life.max(1);
        let mut end = [
            l.angles[0] + l.rotation[0],
            l.angles[1] + l.rotation[1],
            l.angles[2] + l.rotation[2] + l.spin,
        ];
        let _ = &mut end;
        random_curve(&mut model, 304, &[(0, l.angles), (life, end)], l.random);
        let scale: Vec<_> = l
            .keys
            .iter()
            .enumerate()
            .map(|(i, &(t, r, _))| (t, l.scales.get(i).copied().unwrap_or([r; 3])))
            .collect();
        curve(&mut model, 306, &scale);
        (life, l.keys.iter().map(|&(t, _, rgba)| (t, rgba)).collect())
    } else {
        let part = butterfly.unwrap_or(ButterflyPart::Body);
        let flap: Vec<(u32, [f32; 3])> = (0..=60)
            .map(|i| {
                let t = i * 4;
                let phase = (t as f32) * std::f32::consts::TAU / 24.0;
                let s = phase.sin();
                let rot = match part {
                    ButterflyPart::Body => [0.09 * s, 0.0, 0.0],
                    ButterflyPart::LeftWing => [0.09 * s, 0.0, 0.92 * s + 0.14],
                    ButterflyPart::RightWing => [0.09 * s, 0.0, -(0.92 * s + 0.14)],
                };
                (t, rot)
            })
            .collect();
        curve(&mut model, 304, &flap);
        curve(&mut model, 306, &[(0, [1.0; 3])]);
        (240, vec![(0, [136, 130, 150, 245])])
    };
    let offset = model.len() as u16;
    short(&mut model, 66, offset);
    model.extend((0x200 | colors.len() as u32).to_le_bytes());
    for (t, col) in colors {
        model.extend(t.to_le_bytes());
        model.extend(col);
        model.extend(col);
    }
    if let Some(l) = layer {
        animate_uv(&mut model, l);
    }
    let mut life_blk = [0u8; 16];
    put(&mut life_blk, 4, duration);
    let mut movement = vec![0u8; 128];
    put(&mut movement, 0, 4);
    let mut moving = 0u32;
    if let Some(l) = layer {
        if !l.rise.is_empty() && l.rise.len() <= 255 {
            moving = 1;
            put(&mut movement, 4, 2 << 8);
            curve(&mut movement, 56, &[(0, [0.0; 3])]);
            let off = movement.len() as u16;
            short(&mut movement, 58, off);
            movement.extend((l.rise.len() as u32).to_le_bytes());
            for (frame, speed) in l.rise.iter().enumerate() {
                movement.extend((frame as u32).to_le_bytes());
                movement.extend(speed.to_le_bytes());
                movement.extend(0f32.to_le_bytes());
            }
        }
    }
    let mut dir = vec![0u8; 20];
    block(&mut dir, 0, 0, &common);
    block(&mut dir, 4, 5, &model);
    block(&mut dir, 8, 0x12, &life_blk);
    block(&mut dir, 12, moving, &movement);
    block(&mut dir, 16, 0, &joint);
    let mut out = vec![0u8; 48];
    out[..8].copy_from_slice(&template[..8]);
    put(&mut out, 8, dir.len() as u32);
    put(&mut out, 12, 60f32.to_bits());
    put(&mut out, 16, 0x0001_0001);
    put(&mut out, 20, 0x100);
    out.extend(dir);
    Ok(out)
}

/// Parse a CryEngine `.cgf` static FX mesh directly from the user's MHOL client archives.
fn parse_cgf_mesh(bytes: &[u8], scale: f32, center_xyz: bool, double_sided: bool) -> Result<MeshGroup> {
    let chunks = inspect_cry_chunks(bytes)?;
    let mut all_verts: Vec<[f32; 8]> = Vec::new();
    let mut all_tris: Vec<u16> = Vec::new();

    let mut cur_pos: Option<&[u8]> = None;
    let mut cur_nrm: Option<&[u8]> = None;
    let mut cur_uv: Option<&[u8]> = None;
    let mut cur_idx: Option<&[u8]> = None;
    let mut cur_vcnt = 0usize;
    let mut cur_icnt = 0usize;

    let flush = |all_verts: &mut Vec<[f32; 8]>,
                 all_tris: &mut Vec<u16>,
                 p: &mut Option<&[u8]>,
                 n: &mut Option<&[u8]>,
                 u: &mut Option<&[u8]>,
                 ix: &mut Option<&[u8]>,
                 vc: usize,
                 ic: usize| {
        if let (Some(pb), Some(ib)) = (*p, *ix) {
            let base = all_verts.len();
            if base + vc < 65535 {
                for j in 0..vc {
                    let px = f32_le(pb, j * 12);
                    let py = f32_le(pb, j * 12 + 4);
                    let pz = f32_le(pb, j * 12 + 8);
                    let (nx, ny, nz) = if let Some(nb) = *n {
                        if j * 12 + 12 <= nb.len() {
                            (f32_le(nb, j * 12), f32_le(nb, j * 12 + 4), f32_le(nb, j * 12 + 8))
                        } else {
                            (0.0, 0.0, 1.0)
                        }
                    } else {
                        (0.0, 0.0, 1.0)
                    };
                    let (uu, vv) = if let Some(ub) = *u {
                        if j * 8 + 8 <= ub.len() {
                            (f32_le(ub, j * 8), f32_le(ub, j * 8 + 4))
                        } else {
                            (0.0, 0.0)
                        }
                    } else {
                        (0.0, 0.0)
                    };
                    all_verts.push([-px, pz, py, -nx, nz, ny, uu, vv]);
                }
                for t in 0..(ic / 3) {
                    let o = t * 6;
                    if o + 6 <= ib.len() {
                        let a = u16_le(ib, o) as usize;
                        let b = u16_le(ib, o + 2) as usize;
                        let c = u16_le(ib, o + 4) as usize;
                        if a < vc && b < vc && c < vc {
                            all_tris.push((base + a) as u16);
                            all_tris.push((base + b) as u16);
                            all_tris.push((base + c) as u16);
                        }
                    }
                }
            }
        }
        *p = None;
        *n = None;
        *u = None;
        *ix = None;
    };

    for c in &chunks {
        if c.chunk_type != 0xCCCC0016 || c.version != 0x800 {
            continue;
        }
        let end = (c.offset + c.size).min(bytes.len());
        let Some(part) = bytes.get(c.offset..end) else {
            continue;
        };
        if part.len() < 40 {
            continue;
        }
        let stype = u32_le(part, 20);
        let count = u32_le(part, 24) as usize;
        let payload = &part[40..];
        match stype {
            0 => {
                flush(&mut all_verts, &mut all_tris, &mut cur_pos, &mut cur_nrm, &mut cur_uv, &mut cur_idx, cur_vcnt, cur_icnt);
                cur_pos = Some(payload);
                cur_vcnt = count;
            }
            1 => cur_nrm = Some(payload),
            2 => cur_uv = Some(payload),
            5 => {
                cur_idx = Some(payload);
                cur_icnt = count;
            }
            _ => {}
        }
    }
    flush(&mut all_verts, &mut all_tris, &mut cur_pos, &mut cur_nrm, &mut cur_uv, &mut cur_idx, cur_vcnt, cur_icnt);
    ensure!(!all_verts.is_empty() && all_tris.len() >= 3, "empty CGF mesh");

    if center_xyz {
        for axis in 0..3 {
            let mn = all_verts.iter().map(|v| v[axis]).fold(f32::INFINITY, f32::min);
            let mx = all_verts.iter().map(|v| v[axis]).fold(f32::NEG_INFINITY, f32::max);
            let mid = (mn + mx) * 0.5;
            for v in &mut all_verts {
                v[axis] = (v[axis] - mid) * scale;
            }
        }
    } else if (scale - 1.0).abs() > 1e-6 {
        for v in &mut all_verts {
            v[0] *= scale;
            v[1] *= scale;
            v[2] *= scale;
        }
    }
    if double_sided {
        let orig = all_tris.len();
        for k in (0..orig).step_by(3) {
            all_tris.push(all_tris[k]);
            all_tris.push(all_tris[k + 2]);
            all_tris.push(all_tris[k + 1]);
        }
    }

    let vertices: Vec<Vertex> = all_verts
        .into_iter()
        .map(|v| Vertex {
            position: Vec3::new(v[0], v[1], v[2]),
            normal: Vec3::new(v[3], v[4], v[5]).normalize_or_zero(),
            uv: Vec2::new(v[6], v[7]),
            tangent: Vec3::X,
            bitangent: Vec3::Z,
            bones: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        })
        .collect();
    let mut indices = Vec::with_capacity(all_tris.len() + all_tris.len() / 3);
    for tri in all_tris.chunks_exact(3) {
        if !indices.is_empty() {
            indices.push(u16::MAX);
        }
        indices.extend_from_slice(tri);
    }
    Ok(MeshGroup {
        vertices,
        strips: [(0, indices)].into(),
    })
}

fn quad_mesh(l: &FxLayer) -> MeshGroup {
    let [w, h, _] = l.grid;
    let wf = w.max(1) as f32;
    let hf = h.max(1) as f32;
    let mut vertices = Vec::with_capacity(4);
    for (x, y) in [(-1.0f32, 1.0f32), (-1.0, -1.0), (1.0, 1.0), (1.0, -1.0)] {
        let uv = Vec2::new((x + 1.0) * 0.5 / wf, (1.0 - y) * 0.5 / hf);
        let (position, normal) = if l.terrain {
            (Vec3::new(x, 0.0, -y), Vec3::Y)
        } else {
            (Vec3::new(x, y, 0.0), Vec3::Z)
        };
        vertices.push(Vertex {
            position,
            normal,
            uv,
            tangent: Vec3::X,
            bitangent: Vec3::Z,
            bones: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        });
    }
    MeshGroup {
        vertices,
        strips: [(0, vec![0, 1, 2, 3, u16::MAX, 1, 0, 3, 2])].into(),
    }
}

/// Build rigid `wing_light` static mesh from Estrellian's `BD02_root_1` triangles (exact mhol_av.py).
fn build_wing_light_mesh(
    groups: &[MeshGroup],
    group_idx: usize,
    mat_id: u32,
    bd02_joint: u8,
    bd02_origin: Vec3,
) -> Option<MeshGroup> {
    let g = groups.get(group_idx)?;
    let strip = g.strips.get(&mat_id)?;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut remap: BTreeMap<u16, u16> = BTreeMap::new();
    for tri in strip.split(|&x| x == u16::MAX) {
        if tri.len() < 3 {
            continue;
        }
        let ok = tri[..3].iter().all(|&vi| {
            let v = &g.vertices[vi as usize];
            v.bones
                .iter()
                .zip(v.weights.iter())
                .any(|(&b, &w)| b == bd02_joint && w > 0.999)
        });
        if !ok {
            continue;
        }
        if !indices.is_empty() {
            indices.push(u16::MAX);
        }
        for &vi in &tri[..3] {
            let slot = *remap.entry(vi).or_insert_with(|| {
                let idx = vertices.len() as u16;
                let v = &g.vertices[vi as usize];
                let pos = (v.position - bd02_origin + v.normal * 2.2) * 0.7;
                vertices.push(Vertex {
                    position: pos,
                    normal: v.normal,
                    uv: v.uv,
                    tangent: Vec3::X,
                    bitangent: Vec3::Z,
                    bones: [0; 4],
                    weights: [1.0, 0.0, 0.0, 0.0],
                });
                idx
            });
            indices.push(slot);
        }
    }
    if vertices.is_empty() || indices.is_empty() {
        return None;
    }
    Some(MeshGroup {
        vertices,
        strips: [(0, indices)].into(),
    })
}

fn split_butterfly_wing_parts(group: &MeshGroup, origin: Vec3) -> Result<[MeshGroup; 3]> {
    let vcnt = group.vertices.len().min(2760);
    let src = &group.vertices[..vcnt];
    let mut counts = [0u32; 256];
    for v in src {
        counts[usize::from(v.bones[0])] += 1;
    }
    let body_bone = counts
        .iter()
        .enumerate()
        .max_by_key(|&(_, &c)| c)
        .map(|(i, _)| i as u8)
        .unwrap_or(0);
    let scale = 260.0 / 614.0;
    let vertices: Vec<Vertex> = src
        .iter()
        .map(|v| Vertex {
            position: (v.position - origin) * scale,
            normal: v.normal,
            uv: v.uv,
            tangent: v.tangent,
            bitangent: v.bitangent,
            bones: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        })
        .collect();
    let raw_indices = group
        .strips
        .get(&7)
        .or_else(|| group.strips.values().next())
        .context("missing butterfly strip")?;
    let mut buckets: [Vec<u16>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for tri in raw_indices.split(|&i| i == u16::MAX) {
        if tri.len() < 3 {
            continue;
        }
        let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        if a >= vcnt || b >= vcnt || c >= vcnt {
            continue;
        }
        let is_wing = src[a].bones[0] != body_bone
            || src[b].bones[0] != body_bone
            || src[c].bones[0] != body_bone;
        let bucket = if is_wing {
            let cx = (src[a].position.x + src[b].position.x + src[c].position.x) / 3.0 - origin.x;
            if cx >= 0.0 { 1 } else { 2 }
        } else {
            0
        };
        if !buckets[bucket].is_empty() {
            buckets[bucket].push(u16::MAX);
        }
        buckets[bucket].extend_from_slice(&tri[..3]);
    }
    let build_part = |idxs: &[u16]| -> MeshGroup {
        let mut remap = vec![u16::MAX; vcnt];
        let mut pverts = Vec::new();
        let mut pidxs = Vec::with_capacity(idxs.len());
        for &idx in idxs {
            if idx == u16::MAX {
                pidxs.push(u16::MAX);
            } else {
                let slot = &mut remap[usize::from(idx)];
                if *slot == u16::MAX {
                    *slot = pverts.len() as u16;
                    let v = &vertices[usize::from(idx)];
                    pverts.push(Vertex {
                        position: v.position,
                        normal: v.normal,
                        uv: v.uv,
                        tangent: v.tangent,
                        bitangent: v.bitangent,
                        bones: v.bones,
                        weights: v.weights,
                    });
                }
                pidxs.push(*slot);
            }
        }
        MeshGroup {
            vertices: pverts,
            strips: [(0, pidxs)].into(),
        }
    };
    Ok([
        build_part(&buckets[0]),
        build_part(&buckets[1]),
        build_part(&buckets[2]),
    ])
}

fn mesh_from_raw(verts: Vec<[f32; 8]>, tris: Vec<u16>) -> MeshGroup {
    let vertices: Vec<Vertex> = verts
        .into_iter()
        .map(|v| Vertex {
            position: Vec3::new(v[0], v[1], v[2]),
            normal: Vec3::new(v[3], v[4], v[5]).normalize_or_zero(),
            uv: Vec2::new(v[6], v[7]),
            tangent: Vec3::X,
            bitangent: Vec3::Z,
            bones: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        })
        .collect();
    let mut indices = Vec::with_capacity(tris.len() + tris.len() / 3);
    for tri in tris.chunks_exact(3) {
        if !indices.is_empty() {
            indices.push(u16::MAX);
        }
        indices.extend_from_slice(tri);
    }
    MeshGroup {
        vertices,
        strips: [(0, indices)].into(),
    }
}

fn proc_howl_wavefront() -> MeshGroup {
    let mut vs = Vec::with_capacity(9 * 33);
    let mut idx = Vec::new();
    for j in 0..9usize {
        let r = 0.001 + 0.999 * (j as f32) / 8.0;
        for k in 0..33usize {
            let a = std::f32::consts::TAU * (k as f32) / 32.0;
            let (x, y) = (r * a.cos(), r * a.sin());
            vs.push([x, y, 0.62 * (1.0 - r * r), 0.0, 0.0, 1.0, 0.5 + 0.495 * x, 0.5 - 0.495 * y]);
            if j > 0 && k > 0 {
                let n = (vs.len() - 1) as u16;
                idx.extend_from_slice(&[n - 34, n - 1, n, n - 34, n, n - 33, n, n - 1, n - 34, n - 33, n, n - 34]);
            }
        }
    }
    mesh_from_raw(vs, idx)
}

fn proc_blow_mantle(side: usize) -> MeshGroup {
    let strands = if side != 0 { 1usize } else { 3usize };
    let mut vs = Vec::with_capacity(strands * 33 * 17);
    let mut idx = Vec::new();
    for strand in 0..strands {
        for j in 0..33usize {
            let t = (j as f32) / 32.0;
            let rot = std::f32::consts::TAU * (strand as f32) / 3.0 + 3.9 * t + (side as f32);
            let spread = if side != 0 { 0.0 } else { (5.0 + 45.0 * t) * (t * 2.4).sin() };
            for k in 0..17usize {
                let a = (k as f32) * std::f32::consts::TAU / 16.0;
                let twist = 0.18 * (3.0 * a + 13.0 * t).sin()
                    + 0.12 * (5.0 * a - 23.0 * t).cos()
                    + 0.09 * (29.0 * t + strand as f32).sin();
                let mut radius = (16.0 + 119.0 * t.powf(0.75)) * (1.0 + twist) * if side != 0 { 1.0 } else { 0.49 };
                let tail = ((t - 0.76) / 0.24).max(0.0);
                radius *= 1.0 - 0.64 * tail * tail;
                let (x, y) = (a.sin(), a.cos());
                vs.push([
                    x * radius + rot.cos() * spread,
                    y * radius + rot.sin() * spread,
                    620.0 * t,
                    x,
                    y,
                    0.0,
                    (k as f32) / 16.0 + t * 0.33 + (strand as f32) * 0.26,
                    1.8 * t + 0.11 * (a * 3.0 + t * 7.0).sin(),
                ]);
                if j > 0 && k > 0 {
                    let n = (vs.len() - 1) as u16;
                    idx.extend_from_slice(&[n - 18, n - 1, n, n - 18, n, n - 17]);
                }
            }
        }
    }
    mesh_from_raw(vs, idx)
}

fn proc_tail_214() -> MeshGroup {
    let mut vs = Vec::with_capacity(8);
    let mut idx = Vec::new();
    for plane in 0..2usize {
        let j = vs.len() as u16;
        idx.extend_from_slice(&[j, j + 1, j + 2, j + 2, j + 1, j + 3, j + 2, j + 1, j, j + 3, j + 1, j + 2]);
        let pf = plane as f32;
        for z in [-3.0f32, 103.0f32] {
            for x in [-1.0f32, 1.0f32] {
                vs.push([x * (1.0 - pf), x * pf, z, pf, 1.0 - pf, 0.0, 0.5, 0.5 + 0.49 * x]);
            }
        }
    }
    mesh_from_raw(vs, idx)
}

fn proc_nova_boundary(rim: usize) -> MeshGroup {
    let mut vs = Vec::with_capacity(97 * 2);
    let mut idx = Vec::new();
    let rings: [(f32, f32); 2] = if rim == 0 {
        [(0.74, 0.0), (1.0, 0.025)]
    } else {
        [(0.972, 0.008), (1.0, 0.108)]
    };
    for i in 0..97usize {
        let a = std::f32::consts::TAU * (i as f32) / 96.0;
        if i < 96 {
            let j = vs.len() as u16;
            idx.extend_from_slice(&[j, j + 1, j + 2, j + 2, j + 1, j + 3, j + 2, j + 1, j, j + 3, j + 1, j + 2]);
        }
        let u = (((i % 24) as f32) / 12.0 - 1.0).abs();
        for (ji, &(r, y)) in rings.iter().enumerate() {
            vs.push([r * a.cos(), y, r * a.sin(), 0.0, 1.0, 0.0, u, ji as f32]);
        }
    }
    mesh_from_raw(vs, idx)
}

pub struct EstrellianFxExtra<'a> {
    pub diablos_arc: &'a [u8],
    pub include_gs_wind: bool,
    pub force_alpha_blend: bool,
    pub flight_group: &'a MeshGroup,
    pub flight_origin: Vec3,
    pub butterfly_tex_path: &'a str,
    pub body_groups: &'a [MeshGroup],
    pub bd02_joint: u8,
    pub bd02_origin: Vec3,
}

/// Build a full FX bank (`PEL` + `EFL` + `MOD` + `MRL` + `TEX`) for any monster or standalone gear FX archive.
pub fn build_fx_bank(
    idx: &ClientIndex,
    w00_arc: &[u8],
    layers: &[FxLayer],
    pel_path: &str,
    fx_dir: &str,
    max_tex_dim: u32,
    est_extra: Option<EstrellianFxExtra<'_>>,
) -> Result<Vec<Asset>> {
    let entries = arc::entries(w00_arc)?;
    let template = entries
        .iter()
        .find(|e| e.kind == EFL && e.name == r"effect\pl\w00\w00_000")
        .context("missing model EFL template in w00.arc")?
        .unpack()?;
    let _material = entries
        .iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"effect\base\cm153_000");
    let mut base = proof(w00_arc)?;

    let prefix_wings = if est_extra.is_some() { 3usize } else { 0usize };
    let extra_native = if let Some(ref ex) = est_extra {
        let air_tiers = if ex.include_gs_wind { 3usize } else { 1usize };
        let gs = if ex.include_gs_wind { 2usize } else { 0usize };
        air_tiers + 1 + gs // air tiers + cm200_041 + optional GS wind
    } else {
        0usize
    };
    let total_rows = prefix_wings + layers.len() + extra_native;

    let mut pel = b"PEL\0".to_vec();
    for v in [15u32, 0, total_rows as u32] {
        pel.extend_from_slice(&v.to_le_bytes());
    }

    let mut assets = Vec::new();
    let mut atlases: BTreeMap<(String, bool, bool), String> = BTreeMap::new();
    let mut cgf_cache: BTreeMap<(String, u32, bool, bool), MeshGroup> = BTreeMap::new();

    let force_alpha_blend = est_extra.as_ref().is_some_and(|ex| ex.force_alpha_blend);

    // Optional 3-part articulated butterfly meshes for Estrellian (rows 0, 1, 2)
    if let Some(ref ex) = est_extra {
        let mut bmeshes = split_butterfly_wing_parts(ex.flight_group, ex.flight_origin)?.map(Some);
        let b_specs = [
            (format!(r"{fx_dir}\wing_body"), ButterflyPart::Body),
            (format!(r"{fx_dir}\wing_l"), ButterflyPart::LeftWing),
            (format!(r"{fx_dir}\wing_r"), ButterflyPart::RightWing),
        ];
        for (id, (bname, bpart)) in b_specs.iter().enumerate() {
            let mg = bmeshes[id].take().unwrap();
            for (kind, data) in [
                (
                    arc::MATERIAL,
                    mrl::encode_effects(&[mrl::EffectMaterial {
                        name: "wing_fx",
                        atlas: ex.butterfly_tex_path.to_string(),
                        wrap: false,
                        cull: mrl::EffectCull::None,
                        color: [1.0; 4],
                        emission: [0.0; 3],
                    }])?,
                ),
                (arc::MODEL, model::particle_mesh(&mg, &["wing_fx".into()], None)?),
                (EFL, emitter(&template, bname, None, Some(*bpart), force_alpha_blend)?),
            ] {
                assets.push(Asset { name: bname.clone(), kind, data });
            }
            pel.push(bname.len() as u8);
            pel.extend_from_slice(bname.as_bytes());
            pel.push(0);
            short(&mut base, 48, id as u16);
            pel.extend_from_slice(&base);
        }
    }

    // Main FX layers
    for (li, l) in layers.iter().enumerate() {
        let id = prefix_wings + li;
        let atlas_key = (l.file.to_ascii_lowercase(), l.additive, l.crystal_grade);
        if !atlases.contains_key(&atlas_key) {
            let atlas = format!(r"{fx_dir}\atlas{:02}", atlases.len());
            let (mut w, mut h, mut rgba) = if l.file.is_empty() {
                (8u32, 8u32, vec![255u8; 8 * 8 * 4])
            } else {
                match idx.read_bytes(&l.file) {
                    Ok(raw) => decode_dds_rgba8(&raw).unwrap_or((8, 8, vec![255u8; 256])),
                    Err(_) => (8, 8, vec![255u8; 256]),
                }
            };
            if l.crystal_grade {
                grade_crystal_rgba(&mut rgba, false);
            } else if l.additive && rgba.chunks_exact(4).all(|p| p[3] == 255) {
                for p in rgba.chunks_exact_mut(4) {
                    let peak = p[0].max(p[1]).max(p[2]);
                    p[3] = peak.saturating_sub(8);
                    if p[3] == 0 {
                        p[0] = 0;
                        p[1] = 0;
                        p[2] = 0;
                    } else {
                        for c in &mut p[..3] {
                            *c = (u16::from(*c) * 255 / u16::from(peak.max(1))) as u8;
                        }
                    }
                }
            }
            if matches!(l.source.as_str(), "em013_02_insect" | "em013_03_bei_qi") {
                for pixel in rgba.chunks_exact_mut(4) {
                    let peak = *pixel[..3].iter().max().unwrap();
                    let mask = (u16::from(peak.saturating_sub(24)) * 2).min(255);
                    pixel[3] = (u16::from(pixel[3]) * mask / 255) as u8;
                    for c in &mut pixel[..3] {
                        *c = (f32::from(*c) * 1.12).min(230.0) as u8;
                    }
                }
            }
            let tiled = layers
                .iter()
                .any(|x| x.file.eq_ignore_ascii_case(&l.file) && x.grid[0] * x.grid[1] > 1);
            // Cap FX texture dimensions to keep Switch memory & build time snappy
            let fx_limit = max_tex_dim.min(512);
            if !tiled {
                let ds = downsample_rgba(w, h, rgba, fx_limit);
                w = ds.0;
                h = ds.1;
                rgba = ds.2;
            }
            assets.push(Asset {
                name: atlas.clone(),
                kind: arc::TEXTURE,
                data: if tiled {
                    tex::rgba8_unmipped(w, h, &rgba)?
                } else {
                    tex::rgba8(w, h, &rgba)?
                },
            });
            atlases.insert(atlas_key.clone(), atlas);
        }

        let mg = if let Some(ref gref) = l.geo_ref {
            match gref.kind.as_str() {
                "wing_light" => {
                    if let Some(ref ex) = est_extra {
                        build_wing_light_mesh(
                            ex.body_groups,
                            gref.group,
                            gref.material,
                            ex.bd02_joint,
                            ex.bd02_origin,
                        )
                        .unwrap_or_else(|| quad_mesh(l))
                    } else {
                        quad_mesh(l)
                    }
                }
                "proc_howl_wavefront" => proc_howl_wavefront(),
                "proc_blow_mantle" => proc_blow_mantle(gref.group),
                "proc_tail_214" => proc_tail_214(),
                "proc_nova_boundary" => proc_nova_boundary(gref.group),
                _ => {
                    let ckey = (
                        gref.path.to_ascii_lowercase(),
                        (gref.scale * 100.0).round() as u32,
                        gref.center_xyz,
                        gref.double_sided,
                    );
                    if !cgf_cache.contains_key(&ckey) {
                        let parsed = idx
                            .read_bytes(&gref.path)
                            .ok()
                            .and_then(|b| parse_cgf_mesh(&b, gref.scale, gref.center_xyz, gref.double_sided).ok())
                            .unwrap_or_else(|| quad_mesh(l));
                        cgf_cache.insert(ckey.clone(), parsed);
                    }
                    let cached = &cgf_cache[&ckey];
                    MeshGroup {
                        vertices: cached
                            .vertices
                            .iter()
                            .map(|v| Vertex {
                                position: v.position,
                                normal: v.normal,
                                uv: v.uv,
                                tangent: v.tangent,
                                bitangent: v.bitangent,
                                bones: v.bones,
                                weights: v.weights,
                            })
                            .collect(),
                        strips: cached.strips.clone(),
                    }
                }
            }
        } else {
            quad_mesh(l)
        };

        let name = format!(r"{fx_dir}\layer{id:03}");
        let atlas = &atlases[&atlas_key];
        for (kind, data) in [
            (
                arc::MATERIAL,
                mrl::encode_effects(&[mrl::EffectMaterial {
                    name: "wing_fx",
                    atlas: atlas.clone(),
                    wrap: l.wrap,
                    cull: mrl::EffectCull::None,
                    color: [1.0; 4],
                    emission: [0.0; 3],
                }])?,
            ),
            (arc::MODEL, model::particle_mesh(&mg, &["wing_fx".into()], None)?),
            (EFL, emitter(&template, &name, Some(l), None, force_alpha_blend)?),
        ] {
            assets.push(Asset {
                name: name.clone(),
                kind,
                data,
            });
        }
        pel.push(name.len() as u8);
        pel.extend_from_slice(name.as_bytes());
        pel.push(0);
        short(&mut base, 48, id as u16);
        pel.extend_from_slice(&base);
    }

    // Native GU roar shockwaves + GS wind pressure for Estrellian (pulled from user's w00.arc + em007_00.arc)
    if let Some(ref ex) = est_extra {
        let wanted_w00: &[(&str, u32)] = &[
            (r"effect\base\cm101_000", arc::MATERIAL),
            (r"effect\base\cm101_000", arc::MODEL),
            (r"effect\base\cm101_000_HQ_NOMIP", arc::TEXTURE),
            (r"effect\base\cm120_016", arc::MATERIAL),
            (r"effect\base\cm120_016", arc::MODEL),
        ];
        for e in &entries {
            if wanted_w00.iter().any(|&(n, k)| n == e.name && k == e.kind) {
                assets.push(Asset {
                    name: e.name.to_string(),
                    kind: e.kind,
                    data: e.unpack()?,
                });
            }
        }
        let dia_entries = arc::entries(ex.diablos_arc)?;
        let wanted_dia: &[(&str, u32)] = &[
            (r"effect\cm\cm200_040", EFL),
            (r"effect\cm\cm202_050", EFL),
            (r"effect\base\cm202_014", arc::MATERIAL),
            (r"effect\base\cm202_014", arc::MODEL),
            (r"effect\base\cm202_001", 0x4E39_7417),
            (r"effect\base\cm202_003", arc::MATERIAL),
            (r"effect\base\cm202_003", arc::MODEL),
            (r"effect\base\cm120_008", arc::MATERIAL),
            (r"effect\base\cm120_008", arc::MODEL),
            (r"effect\base\cm202_000_GSM_HQ_NOMIP", arc::TEXTURE),
            (r"effect\base\cm202_001_GSM_HQ_NOMIP", arc::TEXTURE),
            (r"effect\base\cm202_003_GSM_HQ_NOMIP", arc::TEXTURE),
            (r"effect\base\cm202_007_GSM_HQ_NOMIP", arc::TEXTURE),
            (r"effect\base\cm120_006_HQ_NOMIP", arc::TEXTURE),
            (r"effect\cm\cm200_041", EFL),
            (r"effect\base\cm200_221", 0x4E39_7417),
            (r"effect\base\cm200_221_GSM_HQ_NOMIP", arc::TEXTURE),
            (r"effect\base\cm202_041", arc::MATERIAL),
            (r"effect\base\cm202_041", arc::MODEL),
        ];
        for e in &dia_entries {
            if wanted_dia.iter().any(|&(n, k)| n == e.name && k == e.kind) {
                let mut data = e.unpack()?;
                if e.name == r"effect\cm\cm202_050" && e.kind == EFL && data.len() >= 64 {
                    let em_cnt = u16::from_le_bytes([data[16], data[17]]) as usize;
                    for i in 0..em_cnt {
                        let doff = 48 + i * 16;
                        if doff + 4 > data.len() {
                            break;
                        }
                        let c_off = 48 + (word(&data, doff) >> 8) as usize;
                        if c_off + 88 <= data.len() && word(&data, c_off + 76) == 0 {
                            let interval = word(&data, c_off + 84).max(1);
                            let bursts = (45 / interval).clamp(2, 18);
                            put(&mut data, c_off + 76, bursts);
                        }
                    }
                }
                assets.push(Asset {
                    name: e.name.to_string(),
                    kind: e.kind,
                    data,
                });
            }
        }
        let mut next_id = prefix_wings + layers.len();
        let air_specs: &[(f32, u32)] = if ex.include_gs_wind {
            &[(1.85, 0x0000_000C), (1.55, 0x0000_0030), (1.40, 0x0000_00C0)]
        } else {
            &[(1.80, 0x0000_000C)]
        };
        let roar_name = r"effect\cm\cm202_050";
        for &(scl, mask) in air_specs {
            let mut row = base;
            for axis in row[32..44].chunks_exact_mut(4) {
                axis.copy_from_slice(&scl.to_le_bytes());
            }
            short(&mut row, 48, next_id as u16);
            row[72..76].copy_from_slice(&mask.to_le_bytes());
            pel.push(roar_name.len() as u8);
            pel.extend_from_slice(roar_name.as_bytes());
            pel.push(0);
            pel.extend_from_slice(&row);
            next_id += 1;
        }
        let mut dia_row = base;
        let g_scl = if ex.include_gs_wind { 1.5f32 } else { 1.4f32 };
        dia_row[32..36].copy_from_slice(&g_scl.to_le_bytes());
        dia_row[36..40].copy_from_slice(&1.0f32.to_le_bytes());
        dia_row[40..44].copy_from_slice(&g_scl.to_le_bytes());
        short(&mut dia_row, 48, next_id as u16);
        dia_row[72..76].copy_from_slice(&u32::MAX.to_le_bytes());
        let gname = r"effect\cm\cm200_041";
        pel.push(gname.len() as u8);
        pel.extend_from_slice(gname.as_bytes());
        pel.push(0);
        pel.extend_from_slice(&dia_row);
        next_id += 1;

        if ex.include_gs_wind {
            let wanted_gs: &[(&str, u32)] = &[
                (r"effect\cm\cm125_005", EFL),
                (r"effect\cm\cm125_006", EFL),
                (r"effect\base\cm100_000", arc::MATERIAL),
                (r"effect\base\cm100_000", 0x4E39_7417),
                (r"effect\base\cm100_000", arc::MODEL),
                (r"effect\base\cm100_000_GSM_HQ_NOMIP", arc::TEXTURE),
                (r"effect\base\cm120_007", arc::MATERIAL),
                (r"effect\base\cm120_007", arc::MODEL),
                (r"effect\base\cm125_000", arc::MATERIAL),
                (r"effect\base\cm125_000", arc::MODEL),
            ];
            for e in &entries {
                if wanted_gs.iter().any(|&(n, k)| n == e.name && k == e.kind) {
                    assets.push(Asset {
                        name: e.name.to_string(),
                        kind: e.kind,
                        data: e.unpack()?,
                    });
                }
            }
            for (n, scl_y, mask) in [
                (r"effect\cm\cm125_005", 4.25f32, 0x3u32),
                (r"effect\cm\cm125_006", 5.0f32, 0x2u32),
            ] {
                let mut r = base;
                r[32..36].copy_from_slice(&5.0f32.to_le_bytes());
                r[36..40].copy_from_slice(&scl_y.to_le_bytes());
                r[40..44].copy_from_slice(&5.0f32.to_le_bytes());
                short(&mut r, 48, next_id as u16);
                r[72..76].copy_from_slice(&mask.to_le_bytes());
                pel.push(n.len() as u8);
                pel.extend_from_slice(n.as_bytes());
                pel.push(0);
                pel.extend_from_slice(&r);
                next_id += 1;
            }
        }
    }

    pel.extend_from_slice(&0u32.to_le_bytes());
    assets.push(Asset {
        kind: PEL,
        name: pel_path.to_string(),
        data: pel,
    });
    Ok(assets)
}

/// Derive `arb_soul.arc` (`effect\arb_soul\swarm`, 25 rows) directly from `em113_02`'s FX assets
/// (exact port of `estrellian-mod/patch34/soul_arc.py`).
pub fn derive_arb_soul_arc(em113_02_assets: &[Asset]) -> Result<Vec<u8>> {
    let pel = em113_02_assets
        .iter()
        .find(|a| a.kind == PEL && a.name == r"effect\pel\em\em113_02u")
        .context("missing em113_02u PEL for arb_soul.arc")?
        .data
        .as_slice();

    // Parse PEL list 1 entries: [len, name, script_len, script, 160B row]
    let mut rows: Vec<(String, Vec<u8>)> = Vec::new();
    let mut off = 12usize;
    let count = u32_le(pel, off) as usize;
    off += 4;
    for _ in 0..count {
        let nlen = pel[off] as usize;
        off += 1;
        let name = String::from_utf8_lossy(&pel[off..off + nlen]).to_string();
        off += nlen;
        let slen = pel[off] as usize;
        let tail_start = off;
        off += 1 + slen + 160;
        rows.push((name, pel[tail_start..off].to_vec()));
    }

    let mut indices = vec![0usize, 1, 2, 302, 303];
    indices.extend(272..291);
    indices.push(496);
    let mut out_pel = pel[..12].to_vec();
    out_pel.extend_from_slice(&(indices.len() as u32).to_le_bytes());

    let mut by_key: BTreeMap<(String, u32), &[u8]> = BTreeMap::new();
    for a in em113_02_assets {
        by_key.insert((a.name.clone(), a.kind), &a.data);
    }

    let mut res_map: BTreeMap<(String, u32), Vec<u8>> = BTreeMap::new();
    for &i in &indices {
        let Some((orig, tail_orig)) = rows.get(i) else {
            continue;
        };
        let new_name = orig.replace("em113_02", "arb_soul");
        let mut tail = tail_orig.clone();
        if i < 3 && tail.len() >= 45 {
            for k in 0..3 {
                tail[33 + k * 4..37 + k * 4].copy_from_slice(&0.19f32.to_le_bytes());
            }
        }
        out_pel.push(new_name.len() as u8);
        out_pel.extend_from_slice(new_name.as_bytes());
        out_pel.extend_from_slice(&tail);

        for kind in [arc::MATERIAL, arc::MODEL, EFL] {
            if let Some(&orig_bytes) = by_key.get(&(orig.clone(), kind)) {
                let mut v = orig_bytes.to_vec();
                if kind == arc::MATERIAL && v.len() >= 28 {
                    let tcnt = u32_le(&v, 12) as usize;
                    let toff = u32_le(&v, 20) as usize;
                    for ti in 0..tcnt {
                        let p = toff + ti * 72 + 8;
                        if p + 64 <= v.len() {
                            let nul = v[p..p + 64].iter().position(|&b| b == 0).unwrap_or(64);
                            if nul > 0 {
                                let tname = String::from_utf8_lossy(&v[p..p + nul]).to_string();
                                let base_fn = tname.rsplit('\\').next().unwrap_or(&tname);
                                let new_tex = format!(r"effect\arb_soul\{base_fn}");
                                if let Some(&tdata) = by_key.get(&(tname.clone(), arc::TEXTURE)) {
                                    res_map.insert((new_tex.clone(), arc::TEXTURE), tdata.to_vec());
                                }
                                let mut slot = [0u8; 64];
                                let nb = new_tex.as_bytes();
                                let n = nb.len().min(63);
                                slot[..n].copy_from_slice(&nb[..n]);
                                v[p..p + 64].copy_from_slice(&slot);
                            }
                        }
                    }
                }
                // Replace orig path bytes with new_name (both same length? em113_02 == 8 chars == arb_soul!)
                let orig_b = orig.as_bytes();
                let new_b = new_name.as_bytes();
                if orig_b.len() == new_b.len() {
                    let mut pos = 0;
                    while pos + orig_b.len() <= v.len() {
                        if &v[pos..pos + orig_b.len()] == orig_b {
                            v[pos..pos + orig_b.len()].copy_from_slice(new_b);
                            pos += orig_b.len();
                        } else {
                            pos += 1;
                        }
                    }
                }
                res_map.insert((new_name.clone(), kind), v);
            }
        }
    }
    out_pel.extend_from_slice(&0u32.to_le_bytes());
    res_map.insert((r"effect\arb_soul\swarm".to_string(), PEL), out_pel);

    let out_assets: Vec<Asset> = res_map
        .into_iter()
        .map(|((name, kind), data)| Asset { name, kind, data })
        .collect();
    arc::encode(&out_assets)
}
