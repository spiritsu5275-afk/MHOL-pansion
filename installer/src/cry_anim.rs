//! Pure-Rust CryEngine 3 `.caf` animation decoder (`CryTek 0744/0745`, `0xCCCC000E` v0x918,
//! `0xCCCC000D` v0x829 48-bit/64-bit smallest-three quats + v0x827 + v0x839) and exact
//! identity-bind FK -> MHGU Switch `LMT v67` builders for Estrellian (`em113_00/02/04`),
//! Starlight Butterflies (`em113_01/03/05`), Lightenna/Poikilos (`em149_00/01`), and
//! Gonngenn Hermitaur (`em151_02`).
use crate::cry_convert::inspect_cry_chunks;
use crate::pak::ClientIndex;
use anyhow::{Context, Result, bail, ensure};
use glam::Vec4;
use mhgu_resource::lmt::{Track, Usage, Writer as LmtWriter};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};

const SCALE: f32 = 100.0;
const S2: f32 = std::f32::consts::FRAC_1_SQRT_2;
const Q_C: [f32; 4] = [0.0, S2, S2, 0.0];
const Q_C_INV: [f32; 4] = [0.0, -S2, -S2, 0.0];

// ---- Small Math Helpers (exact match with extract_mhol_em013.py) ----

#[inline]
pub fn cry_to_gu(v: [f32; 3], scale: f32) -> [f32; 3] {
    [-v[0] * scale, v[2] * scale, v[1] * scale]
}

#[inline]
pub fn q_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

#[inline]
pub fn q_inv(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

#[inline]
pub fn q_norm(q: [f32; 4]) -> [f32; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n < 1e-12 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
    }
}

#[inline]
pub fn q_rot(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let [vx, vy, vz] = v;
    let tx = 2.0 * (y * vz - z * vy);
    let ty = 2.0 * (z * vx - x * vz);
    let tz = 2.0 * (x * vy - y * vx);
    [
        vx + w * tx + (y * tz - z * ty),
        vy + w * ty + (z * tx - x * tz),
        vz + w * tz + (x * ty - y * tx),
    ]
}

#[inline]
fn q_slerp(a: [f32; 4], mut b: [f32; 4], t: f32) -> [f32; 4] {
    let mut dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if dot < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
        dot = -dot;
    }
    if dot > 0.9995 {
        return q_norm([
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
            a[3] + (b[3] - a[3]) * t,
        ]);
    }
    let th = dot.clamp(-1.0, 1.0).acos();
    let s = th.sin();
    let w0 = ((1.0 - t) * th).sin() / s;
    let w1 = (t * th).sin() / s;
    [
        a[0] * w0 + b[0] * w1,
        a[1] * w0 + b[1] * w1,
        a[2] * w0 + b[2] * w1,
        a[3] * w0 + b[3] * w1,
    ]
}

#[inline]
fn v3_lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn v3_add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn v3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn v3_dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = v3_sub(a, b);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

#[inline]
fn q_dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

#[inline]
fn cry_z_yaw(q: [f32; 4]) -> f32 {
    let [x, y, z, w] = q;
    (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z))
}

#[inline]
fn q_from_z(angle: f32) -> [f32; 4] {
    let h = 0.5 * angle;
    [0.0, 0.0, h.sin(), h.cos()]
}

fn mat3_to_quat(m: &[f32; 12]) -> [f32; 4] {
    let (m00, m01, m02) = (m[0], m[1], m[2]);
    let (m10, m11, m12) = (m[4], m[5], m[6]);
    let (m20, m21, m22) = (m[8], m[9], m[10]);
    let tr = m00 + m11 + m22;
    if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        q_norm([(m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s])
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        q_norm([0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s])
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        q_norm([(m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s])
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        q_norm([(m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s])
    }
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[inline]
fn u16_le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
#[allow(dead_code)]
#[inline]
fn i16_le(b: &[u8], o: usize) -> i16 {
    i16::from_le_bytes([b[o], b[o + 1]])
}
#[inline]
fn u32_le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
#[inline]
fn i32_le(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
#[inline]
fn f32_le(b: &[u8], o: usize) -> f32 {
    f32::from_bits(u32_le(b, o))
}

// ---- Full CryEngine Bone Table (with CRC32 cid + bind world/local rotations) ----

#[derive(Debug, Clone)]
pub struct FullCryBone {
    pub idx: usize,
    pub name: String,
    pub cid: u32,
    pub parent_idx: i32,
    pub world_pos: [f32; 3],
    pub world_rot: [f32; 4],
    pub local_pos: [f32; 3],
    pub local_rot: [f32; 4],
}

pub fn parse_full_cry_bones(data: &[u8]) -> Result<Vec<FullCryBone>> {
    let chunks = inspect_cry_chunks(data)?;
    let bone_chunk = chunks
        .iter()
        .find(|c| c.chunk_type == 0xACDC0000 && c.version == 0x800)
        .context("missing CryEngine 0xACDC0000 bone chunk")?;
    let end = (bone_chunk.offset + bone_chunk.size).min(data.len());
    let buf = data.get(bone_chunk.offset..end).context("bone chunk oob")?;

    let mut bones = Vec::new();
    let mut off = 48usize;
    while off + 584 <= buf.len() {
        let cid = u32_le(buf, off);
        let ns = &buf[off + 312..off + 568];
        let nul = ns.iter().position(|&b| b == 0).unwrap_or(ns.len());
        let name = String::from_utf8_lossy(&ns[..nul]).to_string();
        let parent_rel = i32_le(buf, off + 572);
        let mut m = [0.0f32; 12];
        for k in 0..12 {
            m[k] = f32_le(buf, off + 264 + k * 4);
        }
        let world_pos = [m[3], m[7], m[11]];
        let world_rot = mat3_to_quat(&m);
        let parent_idx = if bones.is_empty() {
            -1
        } else {
            bones.len() as i32 + parent_rel
        };
        bones.push(FullCryBone {
            idx: bones.len(),
            name,
            cid,
            parent_idx,
            world_pos,
            world_rot,
            local_pos: world_pos,
            local_rot: world_rot,
        });
        off += 584;
    }
    for i in 0..bones.len() {
        let pi = bones[i].parent_idx;
        if pi >= 0 && (pi as usize) < bones.len() {
            let p_pos = bones[pi as usize].world_pos;
            let p_rot = bones[pi as usize].world_rot;
            let pq_inv = q_inv(p_rot);
            let dp = v3_sub(bones[i].world_pos, p_pos);
            bones[i].local_pos = q_rot(pq_inv, dp);
            bones[i].local_rot = q_norm(q_mul(pq_inv, bones[i].world_rot));
        }
    }
    ensure!(!bones.is_empty(), "empty CryEngine skeleton");
    Ok(bones)
}

// ---- Exact CryEngine .caf Decoder (1:1 port of cry.py) ----

#[derive(Debug, Clone)]
pub struct QuatTrack {
    pub times: Vec<f32>,
    pub values: Vec<[f32; 4]>,
}

impl QuatTrack {
    pub fn sample(&self, t: f32) -> [f32; 4] {
        let n = self.times.len();
        if n == 0 {
            return [0.0, 0.0, 0.0, 1.0];
        }
        if t <= self.times[0] || n == 1 {
            return self.values[0];
        }
        if t >= self.times[n - 1] {
            return self.values[n - 1];
        }
        let idx = self.times.partition_point(|&x| x <= t);
        let i0 = idx.saturating_sub(1);
        let i1 = idx.min(n - 1);
        let dt = self.times[i1] - self.times[i0];
        if dt <= 1e-9 {
            return self.values[i0];
        }
        let f = (t - self.times[i0]) / dt;
        q_slerp(self.values[i0], self.values[i1], f)
    }
}

#[derive(Debug, Clone)]
pub struct Vec3Track {
    pub times: Vec<f32>,
    pub values: Vec<[f32; 3]>,
}

impl Vec3Track {
    pub fn sample(&self, t: f32) -> [f32; 3] {
        let n = self.times.len();
        if n == 0 {
            return [0.0, 0.0, 0.0];
        }
        if t <= self.times[0] || n == 1 {
            return self.values[0];
        }
        if t >= self.times[n - 1] {
            return self.values[n - 1];
        }
        let idx = self.times.partition_point(|&x| x <= t);
        let i0 = idx.saturating_sub(1);
        let i1 = idx.min(n - 1);
        let dt = self.times[i1] - self.times[i0];
        if dt <= 1e-9 {
            return self.values[i0];
        }
        let f = (t - self.times[i0]) / dt;
        v3_lerp(self.values[i0], self.values[i1], f)
    }
}

#[derive(Debug, Clone, Default)]
pub struct JointTrack {
    pub rotation: Option<QuatTrack>,
    pub position: Option<Vec3Track>,
    pub scale: Option<Vec3Track>,
}

#[derive(Debug, Clone)]
pub struct CafClip {
    pub start: i32,
    pub end: i32,
    pub joints: HashMap<u32, JointTrack>,
}

fn quat_bits_cry(word: u64, fmt: u8) -> Result<[f32; 4]> {
    let (vals, index) = match fmt {
        5 => {
            let a = (word & 32767) as f32 / 23170.0 - S2;
            let b = ((word >> 15) & 32767) as f32 / 23170.0 - S2;
            let c = ((word >> 30) & 32767) as f32 / 23170.0 - S2;
            ([a, b, c], (word >> 46) as usize)
        }
        8 => {
            let a = (word & 2_097_151) as f32 / 1_482_909.0 - S2;
            let b = ((word >> 21) & 2_097_151) as f32 / 1_482_909.0 - S2;
            let c = ((word >> 42) & 1_048_575) as f32 / 741_454.0 - S2;
            ([a, b, c], (word >> 62) as usize)
        }
        other => bail!("unsupported CAF rotation format {other}"),
    };
    let omitted = (1.0 - (vals[0] * vals[0] + vals[1] * vals[1] + vals[2] * vals[2])).max(0.0);
    let rem = omitted.sqrt();
    let mut out = [0.0f32; 4];
    let mut k = 0;
    for i in 0..4 {
        if i == index {
            out[i] = rem;
        } else {
            out[i] = vals[k];
            k += 1;
        }
    }
    Ok(q_norm(out))
}

fn unpack_times_cry(buf: &[u8], off: &mut usize, count: usize, fmt: u8) -> Result<Vec<f32>> {
    ensure!(fmt == 1 || fmt == 2, "unsupported CAF keytime format {fmt}");
    let width = if fmt == 1 { 2 } else { 1 };
    ensure!(*off + count * width <= buf.len(), "truncated CAF keytimes");
    let mut out = Vec::with_capacity(count);
    if fmt == 1 {
        for _ in 0..count {
            out.push(u16_le(buf, *off) as f32);
            *off += 2;
        }
    } else {
        for _ in 0..count {
            out.push(buf[*off] as f32);
            *off += 1;
        }
    }
    Ok(out)
}

/// Decode a CryEngine 3 `.caf` binary into frame range + per-joint (CRC32) tracks.
/// Exact 1:1 port of `D:\MHOL-2.0-Local\Tools\MonsterMotion\cry.py`.
pub fn decode_caf(data: &[u8]) -> Result<CafClip> {
    let chunks = inspect_cry_chunks(data)?;
    let mut start = 0i32;
    let mut end = 0i32;
    let mut ticks = 160u32;
    let mut packed: HashMap<u32, JointTrack> = HashMap::new();
    let mut original: HashMap<u32, JointTrack> = HashMap::new();

    for c in &chunks {
        let cend = (c.offset + c.size).min(data.len());
        let Some(buf) = data.get(c.offset..cend) else {
            continue;
        };
        if c.chunk_type == 0xCCCC000E && c.version == 0x918 && buf.len() >= 64 {
            ticks = u32_le(buf, 20).max(1);
            start = i32_le(buf, 56);
            end = i32_le(buf, 60);
        }
    }

    for c in &chunks {
        let cend = (c.offset + c.size).min(data.len());
        let Some(buf) = data.get(c.offset..cend) else {
            continue;
        };
        if c.chunk_type != 0xCCCC000D {
            continue;
        }
        if c.version == 0x829 && buf.len() >= 32 {
            let cid = u32_le(buf, 16);
            let n = u16_le(buf, 20) as usize;
            let m = u16_le(buf, 22) as usize;
            let rf = buf[24];
            let rt = buf[25];
            let _pf = buf[26];
            let pt = buf[27];
            let tf = buf[28];
            let mut cursor = 32usize;
            let mut jt = JointTrack::default();
            let mut rot_times: Option<Vec<f32>> = None;
            if n > 0 {
                let width = if rf == 5 { 6 } else { 8 };
                ensure!(cursor + n * width <= buf.len(), "truncated 0829 rotations");
                let mut rots = Vec::with_capacity(n);
                for i in 0..n {
                    let mut tmp = [0u8; 8];
                    tmp[..width].copy_from_slice(&buf[cursor + i * width..cursor + (i + 1) * width]);
                    rots.push(quat_bits_cry(u64::from_le_bytes(tmp), rf)?);
                }
                cursor += n * width;
                let stamps = unpack_times_cry(buf, &mut cursor, n, rt)?;
                rot_times = Some(stamps.clone());
                jt.rotation = Some(QuatTrack {
                    times: stamps,
                    values: rots,
                });
            }
            if m > 0 {
                ensure!(cursor + m * 12 <= buf.len(), "truncated 0829 positions");
                let mut poss = Vec::with_capacity(m);
                for _ in 0..m {
                    poss.push([f32_le(buf, cursor), f32_le(buf, cursor + 4), f32_le(buf, cursor + 8)]);
                    cursor += 12;
                }
                let stamps = if pt != 0 {
                    unpack_times_cry(buf, &mut cursor, m, tf)?
                } else {
                    rot_times.context("missing shared rotation timestamps in 0829")?
                };
                jt.position = Some(Vec3Track {
                    times: stamps,
                    values: poss,
                });
            }
            packed.insert(cid, jt);
        } else if c.version == 0x827 && buf.len() >= 8 {
            let n = u32_le(buf, 0) as usize;
            let cid = u32_le(buf, 4);
            if 8 + n * 28 > buf.len() {
                continue;
            }
            let mut times = Vec::with_capacity(n);
            let mut poss = Vec::with_capacity(n);
            let mut rots = Vec::with_capacity(n);
            for i in 0..n {
                let off = 8 + i * 28;
                let t = i32_le(buf, off) as f32 / (ticks as f32);
                let px = f32_le(buf, off + 4) / 100.0;
                let py = f32_le(buf, off + 8) / 100.0;
                let pz = f32_le(buf, off + 12) / 100.0;
                let a = f32_le(buf, off + 16);
                let b = f32_le(buf, off + 20);
                let cv = f32_le(buf, off + 24);
                let r = (a * a + b * b + cv * cv).sqrt();
                let w = if r > 1e-12 { -r.sin() / r } else { 0.0 };
                times.push(t);
                poss.push([px, py, pz]);
                rots.push(q_norm([a * w, b * w, cv * w, r.cos()]));
            }
            if !times.is_empty() {
                original.insert(
                    cid,
                    JointTrack {
                        rotation: Some(QuatTrack {
                            times: times.clone(),
                            values: rots,
                        }),
                        position: Some(Vec3Track { times, values: poss }),
                        scale: None,
                    },
                );
            }
        }
    }

    // Second pass: bind 0xCCCC000D v0x839 scale tracks (used by m028 NUS wing fold/unfold)
    for c in &chunks {
        if c.chunk_type != 0xCCCC000D || c.version != 0x839 {
            continue;
        }
        let cend = (c.offset + c.size).min(data.len());
        let Some(buf) = data.get(c.offset..cend) else {
            continue;
        };
        if buf.len() < 28 {
            continue;
        }
        let cid = u32_le(buf, 16);
        let n = u16_le(buf, 20) as usize;
        let fmt = buf[22];
        let share = buf[23];
        let tf = buf[24];
        if fmt != 2 || n == 0 || 28 + n * 12 > buf.len() {
            continue;
        }
        let Some(jt) = packed.get_mut(&cid) else {
            continue;
        };
        let mut cursor = 28usize;
        let mut vals = Vec::with_capacity(n);
        for _ in 0..n {
            vals.push([
                f32_le(buf, cursor),
                f32_le(buf, cursor + 4),
                f32_le(buf, cursor + 8),
            ]);
            cursor += 12;
        }
        let stamps = if share == 0 {
            let Some(ref rt) = jt.rotation else { continue };
            rt.times.clone()
        } else if let Ok(st) = unpack_times_cry(buf, &mut cursor, n, tf) {
            st
        } else {
            continue;
        };
        if stamps.len() == vals.len() {
            jt.scale = Some(Vec3Track {
                times: stamps,
                values: vals,
            });
        }
    }

    let joints = if !packed.is_empty() { packed } else { original };
    ensure!(!joints.is_empty(), "CAF contained no joint tracks");
    Ok(CafClip { start, end, joints })
}

// ---- Recipe Deserialization Types ----

#[derive(Debug, Clone, Deserialize)]
pub struct EstClipSpec {
    pub slot: usize,
    #[allow(dead_code)]
    pub name: String,
    pub caf: String,
    pub overlay_base: Option<String>,
    pub slice: Option<[usize; 2]>,
    #[allow(dead_code)]
    pub frames_30hz: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SimpleClipSpec {
    pub slot: usize,
    #[allow(dead_code)]
    pub name: String,
    pub caf: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NbyRawClipSpec {
    pub slot: usize,
    #[allow(dead_code)]
    pub key: String,
    pub caf: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NbyCutClipSpec {
    pub slot: usize,
    #[allow(dead_code)]
    #[allow(dead_code)]
    pub key: String,
    pub source_key: String,
    pub start_frac: f32,
    pub end_frac: f32,
    pub y0: Option<f32>,
    pub y1: Option<f32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CrabPartSpec {
    #[allow(dead_code)]
    pub key: String,
    pub start: f32,
    pub stop: f32,
    pub speed: f32,
    pub at: f32,
    pub until: f32,
    #[serde(rename = "from")]
    pub from_t: f32,
    pub transition: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CrabClipSpec {
    pub slot: usize,
    #[allow(dead_code)]
    pub key: String,
    pub sequence: Option<String>,
    #[serde(default)]
    pub warning: usize,
    pub frames: usize,
    pub seconds: f32,
    pub parts: Vec<CrabPartSpec>,
}

// ---- Shared LMT Helpers ----

fn densify_30_to_60(tracks: &mut [Track], frames_30: usize) {
    for tr in tracks.iter_mut() {
        if tr.samples.len() < 2 {
            continue;
        }
        debug_assert_eq!(tr.samples.len(), frames_30);
        let mut dense = Vec::with_capacity(2 * frames_30 - 1);
        for pair in tr.samples.windows(2) {
            dense.push(pair[0]);
            let mid = (pair[0] + pair[1]) * 0.5;
            dense.push(if matches!(tr.usage, Usage::Rotation) {
                mid.normalize()
            } else {
                mid
            });
        }
        dense.push(*tr.samples.last().unwrap());
        tr.samples = dense;
    }
}

fn load_caf(idx: &ClientIndex, path: &str, cache: &mut HashMap<String, CafClip>) -> Result<CafClip> {
    let key = path.to_ascii_lowercase();
    if let Some(c) = cache.get(&key) {
        return Ok(c.clone());
    }
    let raw = idx.read_bytes(&key).map_err(|e| anyhow::anyhow!("read CAF {key}: {e}"))?;
    let clip = decode_caf(&raw).with_context(|| format!("decode CAF {key}"))?;
    cache.insert(key, clip.clone());
    Ok(clip)
}

// ---- 1. ESTRELLIAN (em113_00 / em113_02 / em113_04) LMT BUILDER (149 bones, 48/60 clips) ----

#[derive(Debug, Clone)]
pub struct GuBoneInfo {
    pub parent: Option<usize>,
    pub master_idx: Option<usize>,
    pub local_pos: [f32; 3],
    pub world_pos: [f32; 3],
}

fn smooth_heading_est(slot: usize, yaw: &[i32], travel: &[[f32; 3]]) -> Vec<[f32; 3]> {
    if !matches!(slot, 13 | 14 | 17 | 18 | 19 | 20 | 31 | 32) || yaw.len() < 2 {
        return travel.to_vec();
    }
    let limit: i32 = 2 * if matches!(slot, 17..=20) { 520 } else { 335 };
    let slew = |samples: &[i32]| -> Vec<i32> {
        let mut out = Vec::with_capacity(samples.len());
        out.push(samples[0]);
        for &y in &samples[1..] {
            let prev = *out.last().unwrap();
            out.push(y.clamp(prev - limit, prev + limit));
        }
        out
    };
    let forward = slew(yaw);
    let rev: Vec<i32> = yaw.iter().rev().copied().collect();
    let mut backward = slew(&rev);
    backward.reverse();
    let mut result = Vec::with_capacity(yaw.len());
    result.push(0);
    for i in 1..yaw.len() {
        let rem = ((yaw.len() - 1 - i) as i32) * limit;
        let prev = *result.last().unwrap();
        let lo = (prev - limit).max(*yaw.last().unwrap() - rem);
        let hi = (prev + limit).min(*yaw.last().unwrap() + rem);
        result.push(((forward[i] + backward[i]) / 2).clamp(lo, hi));
    }
    let mut path = Vec::with_capacity(travel.len());
    path.push(travel[0]);
    for i in 1..travel.len() {
        let theta = ((yaw[i] - result[i]) as f32) * TAU / 65536.0;
        let dx = travel[i][0] - travel[i - 1][0];
        let dz = travel[i][2] - travel[i - 1][2];
        let [x, _, z] = *path.last().unwrap();
        path.push([
            x + dx * theta.cos() + dz * theta.sin(),
            0.0,
            z + dz * theta.cos() - dx * theta.sin(),
        ]);
    }
    path
}

pub fn build_estrellian_lmt(
    idx: &ClientIndex,
    master: &[FullCryBone],
    gu_bones: &[GuBoneInfo],
    gu_by_name: &HashMap<String, usize>,
    m028_bones: &[FullCryBone],
    m028_fly_caf: &str,
    m028_ratio: f32,
    clips: &[EstClipSpec],
) -> Result<Vec<u8>> {
    let mut caf_cache = HashMap::new();
    let m028_fly = load_caf(idx, m028_fly_caf, &mut caf_cache)?;
    let m028_parts: Vec<usize> = m028_bones
        .iter()
        .enumerate()
        .filter(|(_, b)| b.name.starts_with("WL") || b.name.starts_with("WR"))
        .map(|(i, _)| i)
        .collect();
    let fly_period = (m028_fly.end - m028_fly.start).max(1) as usize;
    let mut m028_poses = Vec::with_capacity(fly_period);
    for f in 0..fly_period {
        let t = (m028_fly.start + f as i32) as f32;
        let mut world = Vec::with_capacity(m028_bones.len());
        for b in m028_bones {
            let lq = m028_fly
                .joints
                .get(&b.cid)
                .and_then(|jt| jt.rotation.as_ref())
                .map(|r| q_norm(r.sample(t)))
                .unwrap_or(b.local_rot);
            let wq = if b.parent_idx >= 0 {
                q_norm(q_mul(world[b.parent_idx as usize], lq))
            } else {
                lq
            };
            world.push(wq);
        }
        let delta = |bi: usize| {
            let q = q_mul(world[bi], q_inv(m028_bones[bi].world_rot));
            q_norm(q_mul(q_mul(Q_C, q), Q_C_INV))
        };
        let body = delta(1);
        let wings: Vec<[f32; 4]> = m028_parts
            .iter()
            .map(|&pi| q_mul(q_inv(body), delta(pi)))
            .collect();
        let bob = m028_fly
            .joints
            .get(&m028_bones[1].cid)
            .and_then(|jt| jt.position.as_ref())
            .map(|p| (p.sample(t)[2] - 1.2) * SCALE * m028_ratio)
            .unwrap_or(0.0);
        m028_poses.push((body, wings, bob));
    }

    // Companion bone indices (matching swarm_rig.py)
    let body_bones = gu_bones.iter().filter(|b| b.master_idx.is_some()).count();
    let skel_root = *gu_by_name.get("BD02_root_1").unwrap_or(&0);
    let mut comp_maps: Vec<(usize, Vec<usize>)> = Vec::with_capacity(10);
    for i in 0..10 {
        let root_name = if i < 5 {
            format!("Bone_fly0{}", i + 1)
        } else {
            format!("Companion{i}")
        };
        let r = *gu_by_name.get(&root_name).unwrap_or(&0);
        let wings: Vec<usize> = m028_parts
            .iter()
            .map(|&pi| {
                *gu_by_name
                    .get(&format!("Fly{i}_{}", m028_bones[pi].name))
                    .unwrap_or(&r)
            })
            .collect();
        comp_maps.push((r, wings));
    }

    let cid_root = crc32_ieee(b"MH_ROOT");
    let fly_cids: HashSet<u32> = (1..=4)
        .map(|k| crc32_ieee(format!("Bone_fly0{k}").as_bytes()))
        .collect();

    let max_slot = clips.iter().map(|c| c.slot).max().unwrap_or(0);
    let mut lmt = LmtWriter::new(max_slot + 1)?;
    let n_gu = gu_bones.len();

    for cspec in clips {
        let clip = load_caf(idx, &cspec.caf, &mut caf_cache)?;
        let base_clip = match &cspec.overlay_base {
            Some(bp) => Some(load_caf(idx, bp, &mut caf_cache)?),
            None => None,
        };
        let body_src = base_clip.as_ref().unwrap_or(&clip);
        let full_frames = (body_src.end - body_src.start + 1).max(2) as usize;
        let (f_start, f_end) = match cspec.slice {
            Some([a, b]) => (a.min(full_frames - 1), b.min(full_frames).max(a + 2)),
            None => (0, full_frames),
        };
        let nframes = (f_end - f_start).max(2);

        let root_tr = body_src.joints.get(&cid_root);
        let t0 = (body_src.start + f_start as i32) as f32;
        let root_p0 = root_tr
            .and_then(|r| r.position.as_ref())
            .map(|p| p.sample(t0))
            .unwrap_or([0.0; 3]);
        let root_q0 = root_tr
            .and_then(|r| r.rotation.as_ref())
            .map(|r| q_norm(r.sample(t0)))
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let mut prev_rp = root_p0;
        let mut prev_yaw = cry_z_yaw(root_q0);
        let mut accum_yaw = 0.0f32;
        let mut accum_rx = 0.0f32;
        let mut accum_rz = 0.0f32;

        let mut root_samples = Vec::with_capacity(nframes);
        let mut yaw_samples = Vec::with_capacity(nframes);
        let mut bone_rots = vec![Vec::with_capacity(nframes); n_gu];
        let mut bone_poss = vec![Vec::with_capacity(nframes); n_gu];

        let step_limit: f32 = match cspec.slot {
            2 => 86.0,
            4 => 82.0,
            20 => 84.0,
            21 => 86.0,
            23 => 73.0,
            _ => 55.0,
        };

        for fi in 0..nframes {
            let t_body = (body_src.start + (f_start + fi) as i32) as f32;
            let t_ov = clip.start as f32
                + ((fi as f32) * ((clip.end - clip.start) as f32) / ((nframes - 1) as f32)).round();

            let rp = root_tr
                .and_then(|r| r.position.as_ref())
                .map(|p| p.sample(t_body))
                .unwrap_or(root_p0);
            let rq = root_tr
                .and_then(|r| r.rotation.as_ref())
                .map(|r| q_norm(r.sample(t_body)))
                .unwrap_or(root_q0);

            let yaw_now = cry_z_yaw(rq);
            let mut dy = yaw_now - prev_yaw;
            while dy > PI {
                dy -= TAU;
            }
            while dy < -PI {
                dy += TAU;
            }
            accum_yaw += dy;
            prev_yaw = yaw_now;
            yaw_samples.push((accum_yaw * (65536.0 / TAU)).round() as i32);

            let q_yaw_inv = q_from_z(-accum_yaw);
            let rq_local = q_norm(q_mul(q_yaw_inv, rq));

            let step_cry = [rp[0] - prev_rp[0], rp[1] - prev_rp[1], 0.0];
            prev_rp = rp;
            let step_local_cry = q_rot(q_yaw_inv, step_cry);
            let mut step_gu = cry_to_gu(step_local_cry, SCALE);
            let hlen = step_gu[0].hypot(step_gu[2]);
            if hlen > step_limit {
                let s = step_limit / hlen;
                step_gu[0] *= s;
                step_gu[2] *= s;
            }
            accum_rx += step_gu[0];
            accum_rz += step_gu[2];
            root_samples.push([accum_rx, 0.0, accum_rz]);

            let dz_jump = ((rp[2] - root_p0[2]) * 0.60).clamp(0.0, 8.5);
            let mut cry_wpos = vec![[0.0f32; 3]; master.len()];
            let mut cry_wrot = vec![[0.0, 0.0, 0.0, 1.0f32]; master.len()];
            cry_wpos[0] = [0.0, 0.0, dz_jump];
            cry_wrot[0] = rq_local;

            for mb in &master[1..] {
                let mi = mb.idx;
                let pi = mb.parent_idx as usize;
                let (tr, ts) = if base_clip.is_some() && fly_cids.contains(&mb.cid) {
                    (clip.joints.get(&mb.cid), t_ov)
                } else {
                    (body_src.joints.get(&mb.cid), t_body)
                };
                let lrot = tr
                    .and_then(|j| j.rotation.as_ref())
                    .map(|r| q_norm(r.sample(ts)))
                    .unwrap_or(mb.local_rot);
                let lpos = tr
                    .and_then(|j| j.position.as_ref())
                    .map(|p| p.sample(ts))
                    .unwrap_or(mb.local_pos);
                let off_w = q_rot(cry_wrot[pi], lpos);
                cry_wpos[mi] = v3_add(cry_wpos[pi], off_w);
                cry_wrot[mi] = q_norm(q_mul(cry_wrot[pi], lrot));
            }

            let mut gu_wpos = vec![[0.0f32; 3]; n_gu];
            let mut gu_wrot = vec![[0.0, 0.0, 0.0, 1.0f32]; n_gu];
            for gu_i in 0..body_bones {
                let mi = gu_bones[gu_i].master_idx.unwrap();
                let mb = &master[mi];
                let q_delta = q_mul(cry_wrot[mi], q_inv(mb.world_rot));
                gu_wrot[gu_i] = q_norm(q_mul(q_mul(Q_C, q_delta), Q_C_INV));
                gu_wpos[gu_i] = cry_to_gu(cry_wpos[mi], SCALE);
            }

            // Animate 10 M028 companion butterflies (exact swarm_rig.py)
            for (ci, (root_b, wing_bs)) in comp_maps.iter().enumerate() {
                let (body_q, ref wings_q, bob) = m028_poses[(fi + ci * 13) % fly_period];
                let u = fi as f32 / (nframes - 1) as f32;
                let arc = if nframes < 61 {
                    0.45 * (TAU * u).sin()
                } else {
                    (((nframes - 1) as f32 / 120.0).round()) * TAU * u
                };
                let theta = ci as f32 * 2.399_963 + arc;
                let radius = 565.0 + 65.0 * (ci % 3) as f32;
                let mut anchor = [
                    radius * theta.sin(),
                    515.0 + 135.0 * (theta * 2.0 + ci as f32).cos() + bob,
                    1.16 * radius * theta.cos() - 40.0,
                ];
                if cspec.slot == 11 {
                    let t1 = (fi as f32 - 81.0 - (ci * 2) as f32) / 60.0;
                    let t2 = (205.0 - fi as f32) / 37.0;
                    let t = t1.min(t2).clamp(0.0, 1.0);
                    let t = t * t * (3.0 - 2.0 * t);
                    let back = gu_wpos[skel_root];
                    let side = if ci % 2 != 0 { 1.0 } else { -1.0 };
                    let folded = [
                        back[0] + side * (110.0 + (ci * 9) as f32),
                        back[1] + 110.0 + (18 * (ci % 4)) as f32 + bob,
                        back[2] + (40 * (ci % 3)) as f32,
                    ];
                    anchor = v3_lerp(anchor, folded, t);
                }
                if ci < 4 && matches!(cspec.slot, 24 | 25) {
                    let edge = fi.min(nframes - 1 - fi) as f32 / 14.0;
                    let w = edge.min(1.0) * if cspec.slot == 25 { 0.58 } else { 1.0 };
                    anchor = v3_lerp(anchor, gu_wpos[*root_b], w);
                }
                gu_wpos[*root_b] = [anchor[0], anchor[1].max(210.0), anchor[2]];
                let yaw_h = (theta + PI * 0.5) * 0.5;
                gu_wrot[*root_b] = q_mul([0.0, yaw_h.sin(), 0.0, yaw_h.cos()], body_q);
                for (&wj, &local_q) in wing_bs.iter().zip(wings_q.iter()) {
                    let off = q_rot(gu_wrot[*root_b], gu_bones[wj].local_pos);
                    gu_wpos[wj] = v3_add(gu_wpos[*root_b], off);
                    gu_wrot[wj] = q_mul(gu_wrot[*root_b], local_q);
                }
            }

            // Convert world poses to GU parent-local tracks
            for gu_i in 0..n_gu {
                let (mut lr, lp) = match gu_bones[gu_i].parent {
                    None => (gu_wrot[gu_i], gu_wpos[gu_i]),
                    Some(gp) => {
                        let pr_inv = q_inv(gu_wrot[gp]);
                        let r = q_norm(q_mul(pr_inv, gu_wrot[gu_i]));
                        let p = q_rot(pr_inv, v3_sub(gu_wpos[gu_i], gu_wpos[gp]));
                        (r, p)
                    }
                };
                if let Some(&prev) = bone_rots[gu_i].last() {
                    if q_dot(prev, lr) < 0.0 {
                        lr = [-lr[0], -lr[1], -lr[2], -lr[3]];
                    }
                }
                bone_rots[gu_i].push(lr);
                bone_poss[gu_i].push(lp);
            }
        }

        let root_samples = smooth_heading_est(cspec.slot, &yaw_samples, &root_samples);
        let travel_scale: f32 = match cspec.slot {
            0 | 9..=11 | 24..=30 | 33..=44 => 0.0,
            1..=4 | 20..=23 | 55 | 58 => 1.0,
            5..=8 | 45..=46 | 56..=57 => 0.25,
            _ => 0.45,
        };

        let mut tracks = Vec::with_capacity(1 + n_gu * 2);
        tracks.push(Track {
            bone: 255,
            usage: Usage::RootTranslation,
            samples: root_samples
                .iter()
                .map(|r| Vec4::new(r[0] * travel_scale, 0.0, r[2] * travel_scale, 0.0))
                .collect(),
        });
        for gu_i in 0..n_gu {
            let rs = &bone_rots[gu_i];
            let ps = &bone_poss[gu_i];
            let r_const = rs.iter().all(|q| {
                (0..4).all(|k| (q[k] - rs[0][k]).abs() < 1e-4)
            });
            let p_const = ps.iter().all(|p| {
                (0..3).all(|k| (p[k] - ps[0][k]).abs() < 0.05)
            });
            let bind_lp = gu_bones[gu_i].local_pos;
            let p_is_bind = p_const && (0..3).all(|k| (ps[0][k] - bind_lp[k]).abs() < 0.05);

            tracks.push(Track {
                bone: gu_i as u8,
                usage: Usage::Rotation,
                samples: if r_const {
                    vec![Vec4::from_array(rs[0])]
                } else {
                    rs.iter().map(|&q| Vec4::from_array(q)).collect()
                },
            });
            if !p_is_bind {
                tracks.push(Track {
                    bone: gu_i as u8,
                    usage: Usage::Translation,
                    samples: if p_const {
                        vec![Vec4::new(ps[0][0], ps[0][1], ps[0][2], 0.0)]
                    } else {
                        ps.iter().map(|p| Vec4::new(p[0], p[1], p[2], 0.0)).collect()
                    },
                });
            }
        }
        densify_30_to_60(&mut tracks, nframes);
        lmt.clip(cspec.slot, (2 * nframes - 1) as u32, &tracks)?;
    }

    Ok(lmt.finish())
}

// ---- 2. STARLIGHT BUTTERFLIES (em113_01/03/05) LMT BUILDER (29 bones, 15 clips) ----
// Exact 1:1 port of `estrellian-mod/patch22/extract_flight.py` + `patch27/builder/src/arbiter.rs`:
// - Bone order: [0=MH_ROOT, 1=BD00, 11=WL00, 14=WR00, ...rest] so GU BDD hurtbox joints [1,2,3] match!
// - Scale = 55.0 (NOT 100.0!) centered on BD00 with HOVER_Y = 105.0; NEVER bakes 60-105m dash root travel!
// - Slot 4 = 38f procedural FLINCH; slot in 9..=12 adds +63 Y; slot 5 compresses vertical rise 0.48x;
//   repivoted WL00/WR00 translations + NUS wing scales (0.32x folded in slot 1 sprint!).

pub const BUTTERFLY_SCALE: f32 = 55.0;
pub const BUTTERFLY_HOVER_Y: f32 = 105.0;

pub fn butterfly_bone_order(n: usize) -> (Vec<usize>, Vec<i32>) {
    let mut order = Vec::with_capacity(n);
    for &b in &[0usize, 1, 11, 14] {
        if b < n {
            order.push(b);
        }
    }
    for i in 0..n {
        if !matches!(i, 0 | 1 | 11 | 14) {
            order.push(i);
        }
    }
    (order, vec![-1; n])
}

pub fn butterfly_model_point(p: [f32; 3], bd00_wpos: [f32; 3]) -> [f32; 3] {
    let d = v3_sub(p, bd00_wpos);
    let g = cry_to_gu(d, BUTTERFLY_SCALE);
    [g[0], g[1] + BUTTERFLY_HOVER_Y, g[2]]
}

fn quat_euler_xyz(rx: f32, ry: f32, rz: f32) -> Vec4 {
    let (sx, cx) = (rx * 0.5).sin_cos();
    let (sy, cy) = (ry * 0.5).sin_cos();
    let (sz, cz) = (rz * 0.5).sin_cos();
    let qx = [sx, 0.0, 0.0, cx];
    let qy = [0.0, sy, 0.0, cy];
    let qz = [0.0, 0.0, sz, cz];
    let q = q_norm(q_mul(q_mul(qx, qy), qz));
    Vec4::from_array(q)
}

pub fn build_butterfly_lmt(
    idx: &ClientIndex,
    m028_bones: &[FullCryBone],
    clips: &[SimpleClipSpec],
) -> Result<Vec<u8>> {
    let mut caf_cache = HashMap::new();
    let n_bones = m028_bones.len();
    ensure!(n_bones == 29, "expected 29 m028 bones, got {n_bones}");

    let (order, _) = butterfly_bone_order(n_bones);
    let mut inv_order = vec![0usize; n_bones];
    for (new_i, &orig_i) in order.iter().enumerate() {
        inv_order[orig_i] = new_i;
    }
    let parents: Vec<i32> = order
        .iter()
        .map(|&orig_i| {
            if orig_i == 0 {
                -1
            } else if orig_i == 11 || orig_i == 14 {
                1
            } else {
                inv_order[m028_bones[orig_i].parent_idx as usize] as i32
            }
        })
        .collect();
    let bd00_wpos = m028_bones[1].world_pos;
    let mut bind = vec![[0.0f32; 3]; n_bones];
    for i in 1..n_bones {
        bind[i] = butterfly_model_point(m028_bones[order[i]].world_pos, bd00_wpos);
    }

    let max_slot = clips.iter().map(|c| c.slot).max().unwrap_or(0).max(14);
    let mut lmt = LmtWriter::new(max_slot + 1)?;

    for cspec in clips {
        let clip = load_caf(idx, &cspec.caf, &mut caf_cache)?;
        let t_start = clip.start * 2;
        let t_end = clip.end * 2;
        let n = ((t_end - t_start + 1).max(2)) as usize;

        let mut bd00_pos = Vec::with_capacity(n);
        let mut rots_per_bone = vec![Vec::with_capacity(n); n_bones];
        let mut wing_pivots = [Vec::with_capacity(n), Vec::with_capacity(n)];
        let mut wing_scales = [Vec::with_capacity(n), Vec::with_capacity(n)];

        for fi in 0..n {
            let t = (t_start + fi as i32) as f32 * 0.5;
            let mut wr = Vec::with_capacity(n_bones);
            let mut delta = Vec::with_capacity(n_bones);
            for b in m028_bones {
                let lrot = clip
                    .joints
                    .get(&b.cid)
                    .and_then(|jt| jt.rotation.as_ref())
                    .map(|r| q_norm(r.sample(t)))
                    .unwrap_or(b.local_rot);
                let wq = if b.parent_idx >= 0 {
                    q_norm(q_mul(wr[b.parent_idx as usize], lrot))
                } else {
                    lrot
                };
                let dq = q_norm(q_mul(q_mul(Q_C, q_mul(wq, q_inv(b.world_rot))), Q_C_INV));
                wr.push(wq);
                delta.push(dq);
            }

            let mut frame_rots = vec![[0.0, 0.0, 0.0, 1.0f32]; n_bones];
            for new_i in 1..n_bones {
                let orig_i = order[new_i];
                let p = parents[new_i] as usize;
                let mut q = if p == 0 {
                    delta[orig_i]
                } else {
                    q_norm(q_mul(q_inv(delta[order[p]]), delta[orig_i]))
                };
                if let Some(&prev) = rots_per_bone[new_i].last() {
                    if q_dot(prev, q) < 0.0 {
                        q = [-q[0], -q[1], -q[2], -q[3]];
                    }
                }
                frame_rots[new_i] = q;
                rots_per_bone[new_i].push(q);
            }

            let bd_local = clip
                .joints
                .get(&m028_bones[1].cid)
                .and_then(|jt| jt.position.as_ref())
                .map(|p| p.sample(t))
                .unwrap_or(bd00_wpos);
            let mut p = butterfly_model_point(q_rot(wr[0], bd_local), bd00_wpos);
            if matches!(cspec.slot, 9..=12) {
                p[1] += 63.0;
            }
            if cspec.slot == 5 {
                p[1] = BUTTERFLY_HOVER_Y + (p[1] - BUTTERFLY_HOVER_Y) * 0.48;
            }
            bd00_pos.push(Vec4::new(p[0], p[1], p[2], 0.0));

            // Reparented WL00 (2) / WR00 (3) pivots + NUS (21 / 22) scales
            let bd01_rot = frame_rots[4];
            let bd01_off = v3_sub(bind[4], bind[1]);
            for (side, (wing, nus)) in [(2usize, 21usize), (3usize, 22usize)].into_iter().enumerate() {
                let piv = v3_add(bd01_off, q_rot(bd01_rot, v3_sub(bind[wing], bind[4])));
                wing_pivots[side].push(Vec4::new(piv[0], piv[1], piv[2], 0.0));
                let sc = clip
                    .joints
                    .get(&m028_bones[order[nus]].cid)
                    .and_then(|jt| jt.scale.as_ref())
                    .map(|s| s.sample(t))
                    .unwrap_or(if cspec.slot == 1 { [0.32; 3] } else { [1.0; 3] });
                wing_scales[side].push(Vec4::new(sc[0], sc[1], sc[2], 1.0));
            }
        }

        let mut tracks = Vec::with_capacity(34);
        tracks.push(Track {
            bone: 255,
            usage: Usage::RootTranslation,
            samples: vec![Vec4::ZERO; n],
        });
        tracks.push(Track {
            bone: 1,
            usage: Usage::Translation,
            samples: bd00_pos,
        });
        for i in 1..n_bones {
            tracks.push(Track {
                bone: i as u8,
                usage: Usage::Rotation,
                samples: rots_per_bone[i].iter().map(|&q| Vec4::from_array(q)).collect(),
            });
        }
        for side in 0..2 {
            tracks.push(Track {
                bone: (2 + side) as u8,
                usage: Usage::Translation,
                samples: wing_pivots[side].clone(),
            });
            tracks.push(Track {
                bone: (21 + side) as u8,
                usage: Usage::Scale,
                samples: wing_scales[side].clone(),
            });
        }
        lmt.clip(cspec.slot, n as u32, &tracks)?;
    }

    // Slot 4: procedural 38f FLINCH (exact arbiter.rs stagger knockback recoil!)
    {
        let n = 38usize;
        let mut root_t = Vec::with_capacity(n);
        let mut body_t = Vec::with_capacity(n);
        let mut body_r = Vec::with_capacity(n);
        let mut wl_r = Vec::with_capacity(n);
        let mut wr_r = Vec::with_capacity(n);
        for i in 0..n {
            let u = i as f32 / (n - 1) as f32;
            let z = -120.0 * (u.min(0.45) / 0.45);
            let pitch = -0.62 * (u * PI).sin();
            let roll = 0.35 * (u * 2.0 * TAU).sin() * (1.0 - u);
            let flap_l = (u * 4.5 * TAU).sin() * 0.95;
            let flap_r = (u * 4.5 * TAU + 0.9).sin() * 0.95;
            root_t.push(Vec4::new(0.0, 0.0, z, 0.0));
            body_t.push(Vec4::new(0.0, BUTTERFLY_HOVER_Y + 18.0 * (u * PI).sin(), 0.0, 0.0));
            body_r.push(quat_euler_xyz(pitch, 0.0, roll));
            wl_r.push(quat_euler_xyz(0.0, 0.0, flap_l));
            wr_r.push(quat_euler_xyz(0.0, 0.0, -flap_r));
        }
        lmt.clip(
            4,
            n as u32,
            &[
                Track { bone: 255, usage: Usage::RootTranslation, samples: root_t },
                Track { bone: 1, usage: Usage::Translation, samples: body_t },
                Track { bone: 1, usage: Usage::Rotation, samples: body_r },
                Track { bone: 2, usage: Usage::Rotation, samples: wl_r },
                Track { bone: 3, usage: Usage::Rotation, samples: wr_r },
            ],
        )?;
    }

    Ok(lmt.finish())
}

// ---- 3. BEETLES (em149_00 / em149_01) LMT BUILDER (39 bones, 146 clips) ----

fn smooth_v3(seq: &[[f32; 3]]) -> Vec<[f32; 3]> {
    if seq.len() < 3 {
        return seq.to_vec();
    }
    let mut out = Vec::with_capacity(seq.len());
    out.push(seq[0]);
    for i in 1..seq.len() - 1 {
        let mid = v3_lerp(seq[i - 1], seq[i + 1], 0.5);
        out.push(v3_lerp(seq[i], mid, 0.5));
    }
    out.push(*seq.last().unwrap());
    out
}

fn nby_wing_window(slot: usize, airborne: bool) -> (i32, Option<i32>) {
    match slot {
        2 => (0, None),
        3 => (17, None),
        4 => (0, Some(18)),
        6 => (12, Some(48)),
        19 => (0, Some(10)),
        26 => (38, None),
        27 => (0, None),
        28 => (0, Some(1)),
        31 => (76, None),
        32 => (18, Some(185)),
        34 => (65535, None), // slot 34 keeps original WL00/WR00 membrane tracks
        38 | 39 | 40 | 42 | 43 | 44 | 45 | 46 | 76 | 77 => (0, None),
        48 => (51, None),
        50 => (0, Some(58)),
        51 => (2, Some(120)),
        55 => (0, Some(107)),
        110 => (0, Some(46)),
        111 => (14, None),
        _ => if airborne { (0, None) } else { (65535, None) },
    }
}

fn is_nby_airborne(key: &str) -> bool {
    matches!(
        key,
        "100" | "102" | "103" | "104" | "105" | "106" | "107" | "107a" | "108" | "110" | "111"
            | "112" | "113" | "114" | "115" | "116" | "117" | "121" | "122" | "124" | "124a"
            | "124b" | "124c" | "124_gai" | "125" | "126" | "127" | "130" | "131" | "132"
            | "133" | "134" | "135" | "diveattack" | "airslash" | "35" | "35_end"
    )
}

#[derive(Clone)]
struct BakedClip {
    slot: usize,
    #[allow(dead_code)]
    key: String,
    root: Vec<[f32; 3]>,
    rots: Vec<Vec<[f32; 4]>>,
    poss: Vec<Vec<[f32; 3]>>,
}

pub fn build_beetle_lmt(
    idx: &ClientIndex,
    sk: &[FullCryBone],
    wings_open_caf: &str,
    wings_close_caf: &str,
    wings_opening_caf: &str,
    raw_clips: &[NbyRawClipSpec],
    cut_clips: &[NbyCutClipSpec],
) -> Result<Vec<u8>> {
    let mut caf_cache = HashMap::new();
    let wings = load_caf(idx, wings_open_caf, &mut caf_cache)?;
    let close = load_caf(idx, wings_close_caf, &mut caf_cache)?;
    let opening = load_caf(idx, wings_opening_caf, &mut caf_cache)?;
    let n_gu = sk.len() - 1; // 39 bones (sk[1..])
    let root_cid = sk[0].cid;

    let mut baked: Vec<BakedClip> = Vec::with_capacity(raw_clips.len() + cut_clips.len());
    let mut by_key: HashMap<String, usize> = HashMap::new();

    for rc in raw_clips {
        let c = load_caf(idx, &rc.caf, &mut caf_cache)?;
        let nframes = (c.end - c.start + 1).max(2) as usize;
        let rt = c.joints.get(&root_cid);
        let rp_at = |t: f32| {
            rt.and_then(|j| j.position.as_ref())
                .map(|p| p.sample(t))
                .unwrap_or([0.0; 3])
        };
        let rq_at = |t: f32| {
            rt.and_then(|j| j.rotation.as_ref())
                .map(|r| q_norm(r.sample(t)))
                .unwrap_or([0.0, 0.0, 0.0, 1.0])
        };
        let t_start = c.start as f32;
        let rp0 = rp_at(t_start);
        let mut prev = rp0;
        let mut last = cry_z_yaw(rq_at(t_start));
        let mut theta = 0.0f32;
        let mut rx = 0.0f32;
        let mut rz = 0.0f32;

        let airborne = is_nby_airborne(&rc.key);
        let (lo, hi) = nby_wing_window(rc.slot, airborne);
        let base_alt: f32 = match rc.slot {
            39 | 40 | 41 => 0.974,
            20 => 1.50,
            87 | 88 => 2.25,
            35 | 110 => 3.88,
            _ => if airborne { 4.0 } else { 0.0 },
        };

        let mut root = Vec::with_capacity(nframes);
        let mut rots = vec![Vec::with_capacity(nframes); n_gu];
        let mut poss = vec![Vec::with_capacity(nframes); n_gu];

        for fi in 0..nframes {
            let t = (c.start + fi as i32) as f32;
            let r = rp_at(t);
            let q = rq_at(t);
            let a = cry_z_yaw(q);
            let mut da = a - last;
            while da > PI {
                da -= TAU;
            }
            while da < -PI {
                da += TAU;
            }
            theta += da;
            last = a;
            let inv = q_from_z(-theta);
            let [dx, _, dz] = cry_to_gu(q_rot(inv, v3_sub(r, prev)), SCALE);
            prev = r;
            let factor = (56.0 / dx.hypot(dz).max(1.0)).min(1.0);
            rx += dx * factor;
            rz += dz * factor;
            root.push([rx, 0.0, rz]);

            let height = (r[2] - rp0[2]) + base_alt;
            let k = fi as i32;
            let mut pos = vec![[0.0, 0.0, height]];
            let mut rot = vec![q_norm(q_mul(inv, q))];
            let mut gpos = Vec::with_capacity(n_gu);
            let mut grot = Vec::with_capacity(n_gu);

            for j in &sk[1..] {
                let p = j.parent_idx as usize;
                let cid = j.cid;
                let tr = c.joints.get(&cid);
                let mut lp = tr
                    .and_then(|x| x.position.as_ref())
                    .map(|x| x.sample(t))
                    .unwrap_or(j.local_pos);
                let mut lq = tr
                    .and_then(|x| x.rotation.as_ref())
                    .map(|x| q_norm(x.sample(t)))
                    .unwrap_or(j.local_rot);

                if !(rc.slot == 34 && (j.name == "WL00" || j.name == "WR00"))
                    && !rc.key.starts_with("wings_")
                    && wings.joints.contains_key(&cid)
                    && close.joints.contains_key(&cid)
                {
                    let rising = lo > 0 && k >= lo && hi.map_or(true, |h| k - lo <= h - k);
                    let folded = if rising {
                        opening.joints.get(&cid)
                    } else {
                        close.joints.get(&cid)
                    };
                    let flap = &wings.joints[&cid];
                    let wlen = (wings.end - wings.start).max(1);
                    let ft = (wings.start + ((k - lo).rem_euclid(wlen))) as f32;
                    let e_lo = if lo != 0 { k - lo } else { 20 };
                    let e_hi = hi.map_or(20, |h| h - k);
                    let edge = e_lo.min(e_hi);
                    let blend = ((edge as f32 - 4.0) / 3.0).clamp(0.0, 1.0);
                    let ct = if rising {
                        (opening.start + edge.min(4)) as f32
                    } else {
                        (close.end - edge.max(0).min(4)) as f32
                    };
                    let fa_p = folded
                        .and_then(|f| f.position.as_ref())
                        .map(|p| p.sample(ct))
                        .unwrap_or(j.local_pos);
                    let fb_p = flap
                        .position
                        .as_ref()
                        .map(|p| p.sample(ft))
                        .unwrap_or(j.local_pos);
                    lp = v3_lerp(fa_p, fb_p, blend);

                    let fa_q = folded
                        .and_then(|f| f.rotation.as_ref())
                        .map(|r| q_norm(r.sample(ct)))
                        .unwrap_or(j.local_rot);
                    let fb_q = flap
                        .rotation
                        .as_ref()
                        .map(|r| q_norm(r.sample(ft)))
                        .unwrap_or(j.local_rot);
                    lq = q_slerp(fa_q, fb_q, blend);
                }

                let wp = v3_add(pos[p], q_rot(rot[p], lp));
                let wr = q_norm(q_mul(rot[p], lq));
                pos.push(wp);
                rot.push(wr);

                let gp = cry_to_gu(wp, SCALE);
                let gq = q_norm(q_mul(q_mul(Q_C, q_mul(wr, q_inv(j.world_rot))), Q_C_INV));
                gpos.push(gp);
                grot.push(gq);

                let (mut lr, lpos_gu) = if p != 0 {
                    let qi = q_inv(grot[p - 1]);
                    (
                        q_norm(q_mul(qi, gq)),
                        q_rot(qi, v3_sub(gp, gpos[p - 1])),
                    )
                } else {
                    (gq, gp)
                };
                let gi = j.idx - 1;
                if let Some(&prev_q) = rots[gi].last() {
                    if q_dot(prev_q, lr) < 0.0 {
                        lr = [-lr[0], -lr[1], -lr[2], -lr[3]];
                    }
                }
                rots[gi].push(lr);
                poss[gi].push(lpos_gu);
            }
        }

        // Compress high aerial peaks on BD00 + smooth
        let plen = poss[0].len();
        for (k, p) in poss[0].iter_mut().enumerate() {
            let mut y = p[1];
            if rc.slot == 55 && k + 9 >= plen {
                let u = (k as f32 - plen as f32 + 9.0) / 8.0;
                y -= 97.0 * u * u;
            }
            p[1] = y.min(230.0 + 0.24 * (y - 230.0)).max(35.0);
        }
        poss[0] = smooth_v3(&smooth_v3(&poss[0]));
        root = smooth_v3(&smooth_v3(&root));

        by_key.insert(rc.key.clone(), baked.len());
        baked.push(BakedClip {
            slot: rc.slot,
            key: rc.key.clone(),
            root,
            rots,
            poss,
        });
    }

    // Expand 32 sequence cuts (slots 114..145, exact action_cuts.py)
    for cut in cut_clips {
        let src_idx = *by_key
            .get(&cut.source_key)
            .with_context(|| format!("missing beetle cut source {}", cut.source_key))?;
        let src = &baked[src_idx];
        let src_len = src.root.len();
        let start = cut.start_frac * (src_len - 1) as f32;
        let end = cut.end_frac * (src_len - 1) as f32;
        let n = ((end - start).round() as usize + 1).max(2);
        let times: Vec<f32> = (0..n)
            .map(|i| start + (end - start) * (i as f32) / ((n - 1) as f32))
            .collect();

        let sample_v3 = |pts: &[[f32; 3]]| -> Vec<[f32; 3]> {
            times
                .iter()
                .map(|&t| {
                    let i0 = (t.floor() as usize).min(pts.len() - 1);
                    let i1 = (i0 + 1).min(pts.len() - 1);
                    v3_lerp(pts[i0], pts[i1], t - i0 as f32)
                })
                .collect()
        };
        let sample_q = |pts: &[[f32; 4]]| -> Vec<[f32; 4]> {
            times
                .iter()
                .map(|&t| {
                    let i0 = (t.floor() as usize).min(pts.len() - 1);
                    let i1 = (i0 + 1).min(pts.len() - 1);
                    q_slerp(pts[i0], pts[i1], t - i0 as f32)
                })
                .collect()
        };

        let path = sample_v3(&src.root);
        let mut root = Vec::with_capacity(n);
        root.push([0.0; 3]);
        for pair in path.windows(2) {
            let ds = v3_sub(pair[1], pair[0]);
            let d = v3_dist(pair[0], pair[1]);
            let s = (56.0 / d.max(1.0)).min(1.0);
            let prev = *root.last().unwrap();
            root.push([prev[0] + ds[0] * s, prev[1] + ds[1] * s, prev[2] + ds[2] * s]);
        }

        let mut rots = Vec::with_capacity(n_gu);
        let mut poss = Vec::with_capacity(n_gu);
        for j in 0..n_gu {
            let mut ps = sample_v3(&src.poss[j]);
            let rs = sample_q(&src.rots[j]);
            if j == 0 {
                for (at, y_opt, step) in [(0usize, cut.y0, 1isize), (n - 1, cut.y1, -1isize)] {
                    if let Some(y) = y_opt {
                        let d = y - ps[at][1];
                        let len = (n - 1).min(9);
                        for k in 0..=len {
                            let idx = (at as isize + step * k as isize) as usize;
                            let u = k as f32 / len as f32;
                            ps[idx][1] = (ps[idx][1] + d * (1.0 - u) * (1.0 - u) * (1.0 + 2.0 * u))
                                .max(35.0);
                        }
                    }
                }
            }
            rots.push(rs);
            poss.push(ps);
        }
        baked.push(BakedClip {
            slot: cut.slot,
            key: format!("cut_{}", cut.slot),
            root,
            rots,
            poss,
        });
    }

    // Endpoint BD00 easing between chained cuts (exact action_cuts.py)
    let adjust = |baked: &mut [BakedClip], i: usize, at_end: bool, target: [f32; 3]| {
        if i >= baked.len() {
            return;
        }
        let ps = &mut baked[i].poss[0];
        let n = ps.len();
        let width = (n - 1).min(12);
        let at = if at_end { n - 1 } else { 0 };
        let delta = v3_sub(target, ps[at]);
        for j in 0..width {
            let k = if at_end { n - 1 - j } else { j };
            let u = j as f32 / width as f32;
            let e = (1.0 - u) * (1.0 - u) * (1.0 + 2.0 * u);
            ps[k][0] += delta[0] * e;
            ps[k][1] = (ps[k][1] + delta[1] * e).max(35.0);
            ps[k][2] += delta[2] * e;
        }
    };
    if baked.len() > 30 {
        let mid30 = v3_lerp(*baked[30].poss[0].last().unwrap(), baked[30].poss[0][0], 0.5);
        adjust(&mut baked, 30, true, mid30);
    }
    if baked.len() > 142 {
        let t27 = baked[27].poss[0][0];
        adjust(&mut baked, 115, true, t27);
        adjust(&mut baked, 142, true, t27);
        for &(prev, nxt) in &[
            (114, 115), (116, 117), (118, 119), (120, 121), (119, 122), (125, 126),
            (127, 128), (129, 130), (131, 132), (132, 133), (143, 144), (144, 145),
        ] {
            if nxt < baked.len() {
                let target = *baked[prev].poss[0].last().unwrap();
                adjust(&mut baked, nxt, false, target);
            }
        }
        if 122 < baked.len() {
            let target = baked[122].poss[0][0];
            adjust(&mut baked, 121, true, target);
        }
    }

    // Write LMT v67 (146 clips, 30Hz -> 60Hz)
    let max_slot = baked.iter().map(|c| c.slot).max().unwrap_or(0);
    let mut lmt = LmtWriter::new(max_slot + 1)?;
    for c in &baked {
        let nf = c.root.len();
        let mut tracks = Vec::with_capacity(1 + n_gu * 2);
        tracks.push(Track {
            bone: 255,
            usage: Usage::RootTranslation,
            samples: c.root.iter().map(|r| Vec4::new(r[0], 0.0, r[2], 0.0)).collect(),
        });
        for j in 0..n_gu {
            tracks.push(Track {
                bone: j as u8,
                usage: Usage::Rotation,
                samples: c.rots[j].iter().map(|&q| Vec4::from_array(q)).collect(),
            });
            tracks.push(Track {
                bone: j as u8,
                usage: Usage::Translation,
                samples: c.poss[j].iter().map(|p| Vec4::new(p[0], p[1], p[2], 0.0)).collect(),
            });
        }
        densify_30_to_60(&mut tracks, nf);
        lmt.clip(c.slot, (2 * nf - 1) as u32, &tracks)?;
    }

    Ok(lmt.finish())
}

// ---- 4. AOI HERMITAUR (em151_02) LMT BUILDER (44 bones, 175 clips @ 60Hz) ----

struct RawCrabClip {
    rots: Vec<Vec<[f32; 4]>>, // [frame][bone]
    poss: Vec<Vec<[f32; 3]>>, // [frame][bone]
    root: Vec<[f32; 3]>,
}

fn sample_crab_raw(
    raw: &RawCrabClip,
    t: f32,
) -> (Vec<[f32; 4]>, Vec<[f32; 3]>, [f32; 3]) {
    let n = raw.root.len();
    let tc = t.clamp(0.0, (n - 1) as f32);
    let i0 = (tc.floor() as usize).min(n - 1);
    let i1 = (i0 + 1).min(n - 1);
    let f = tc - i0 as f32;
    let nb = raw.rots[0].len();
    let mut rots = Vec::with_capacity(nb);
    let mut poss = Vec::with_capacity(nb);
    for b in 0..nb {
        rots.push(q_slerp(raw.rots[i0][b], raw.rots[i1][b], f));
        poss.push(v3_lerp(raw.poss[i0][b], raw.poss[i1][b], f));
    }
    let root = v3_lerp(raw.root[i0], raw.root[i1], f);
    (rots, poss, root)
}

pub fn build_crab_lmt(
    idx: &ClientIndex,
    sk: &[FullCryBone],
    raw_cafs: &HashMap<String, String>,
    clips: &[CrabClipSpec],
) -> Result<Vec<u8>> {
    let mut caf_cache = HashMap::new();
    let n_gu = sk.len() - 1; // 44 bones
    let root_cid = sk[0].cid;

    // Decode & bake each unique source CAF into 30Hz GU local tracks
    let mut bank: HashMap<String, RawCrabClip> = HashMap::with_capacity(raw_cafs.len());
    for (key, caf_path) in raw_cafs {
        let c = load_caf(idx, caf_path, &mut caf_cache)?;
        let nframes = (c.end - c.start + 1).max(2) as usize;
        let rt = c.joints.get(&root_cid);
        let rp_at = |t: f32| {
            rt.and_then(|j| j.position.as_ref())
                .map(|p| p.sample(t))
                .unwrap_or([0.0; 3])
        };
        let rq_at = |t: f32| {
            rt.and_then(|j| j.rotation.as_ref())
                .map(|r| q_norm(r.sample(t)))
                .unwrap_or([0.0, 0.0, 0.0, 1.0])
        };
        let rp0 = rp_at(c.start as f32);
        let mut prev = rp0;
        let mut last = cry_z_yaw(rq_at(c.start as f32));
        let mut theta = 0.0f32;
        let mut rx = 0.0f32;
        let mut rz = 0.0f32;

        let mut rots: Vec<Vec<[f32; 4]>> = Vec::with_capacity(nframes);
        let mut poss: Vec<Vec<[f32; 3]>> = Vec::with_capacity(nframes);
        let mut root: Vec<[f32; 3]> = Vec::with_capacity(nframes);

        for fi in 0..nframes {
            let t = (c.start + fi as i32) as f32;
            let r = rp_at(t);
            let q = rq_at(t);
            let a = cry_z_yaw(q);
            let mut da = a - last;
            while da > PI {
                da -= TAU;
            }
            while da < -PI {
                da += TAU;
            }
            theta += da;
            last = a;
            let inv = q_from_z(-theta);
            let [dx, _, dz] = cry_to_gu(q_rot(inv, v3_sub(r, prev)), SCALE);
            prev = r;
            rx += dx;
            rz += dz;
            root.push([rx, 0.0, rz]);

            let height = r[2] - rp0[2];
            let mut pos = vec![[0.0, 0.0, height]];
            let mut rot = vec![q_norm(q_mul(inv, q))];
            let mut gpos = Vec::with_capacity(n_gu);
            let mut grot = Vec::with_capacity(n_gu);
            let mut fr_rots = Vec::with_capacity(n_gu);
            let mut fr_poss = Vec::with_capacity(n_gu);

            for j in &sk[1..] {
                let p = j.parent_idx as usize;
                let tr = c.joints.get(&j.cid);
                let lp = tr
                    .and_then(|x| x.position.as_ref())
                    .map(|x| x.sample(t))
                    .unwrap_or(j.local_pos);
                let lq = tr
                    .and_then(|x| x.rotation.as_ref())
                    .map(|x| q_norm(x.sample(t)))
                    .unwrap_or(j.local_rot);
                let wp = v3_add(pos[p], q_rot(rot[p], lp));
                let wr = q_norm(q_mul(rot[p], lq));
                pos.push(wp);
                rot.push(wr);

                let gp = cry_to_gu(wp, SCALE);
                let gq = q_norm(q_mul(q_mul(Q_C, q_mul(wr, q_inv(j.world_rot))), Q_C_INV));
                gpos.push(gp);
                grot.push(gq);

                let (mut lr, lpos_gu) = if p != 0 {
                    let qi = q_inv(grot[p - 1]);
                    (
                        q_norm(q_mul(qi, gq)),
                        q_rot(qi, v3_sub(gp, gpos[p - 1])),
                    )
                } else {
                    (gq, gp)
                };
                if fi > 0 {
                    let prev_q = rots[fi - 1][j.idx - 1];
                    if q_dot(prev_q, lr) < 0.0 {
                        lr = [-lr[0], -lr[1], -lr[2], -lr[3]];
                    }
                }
                fr_rots.push(lr);
                fr_poss.push(lpos_gu);
            }
            rots.push(fr_rots);
            poss.push(fr_poss);
        }
        bank.insert(key.clone(), RawCrabClip { rots, poss, root });
    }

    // Splice & resample all 175 clips onto GU's 60Hz clock (exact sequences.py)
    let max_slot = clips.iter().map(|c| c.slot).max().unwrap_or(0);
    let mut lmt = LmtWriter::new(max_slot + 1)?;

    for cspec in clips {
        let body_frames = cspec.frames.saturating_sub(cspec.warning).max(2);
        let end = body_frames - 1;
        let mut q_out: Vec<Vec<[f32; 4]>> = Vec::with_capacity(cspec.frames);
        let mut p_out: Vec<Vec<[f32; 3]>> = Vec::with_capacity(cspec.frames);
        let mut r_out: Vec<[f32; 3]> = Vec::with_capacity(cspec.frames);

        // Compute base root accumulation per part
        let mut part_base_roots = Vec::with_capacity(cspec.parts.len());
        let mut acc_root = [0.0f32; 3];
        for part in &cspec.parts {
            let src = bank
                .get(&part.key)
                .with_context(|| format!("missing crab CAF {}", part.key))?;
            let (_, _, r0) = sample_crab_raw(src, part.start);
            let (_, _, r1) = sample_crab_raw(src, part.stop);
            part_base_roots.push((acc_root, r0));
            acc_root = v3_add(acc_root, v3_sub(r1, r0));
        }

        for fi in 0..=end {
            let sec = if end > 0 {
                (fi as f32 / end as f32) * cspec.seconds
            } else {
                0.0
            };
            // Find active part
            let mut pidx = cspec.parts.len() - 1;
            for (k, p) in cspec.parts.iter().enumerate() {
                let dur = (p.until - p.from_t) / p.speed.max(1e-6);
                if sec <= p.at + dur + 1e-5 {
                    pidx = k;
                    break;
                }
            }
            let part = &cspec.parts[pidx];
            let src = &bank[&part.key];
            let local_t = part.start + (sec - part.at).max(0.0) * part.speed * 30.0;
            let local_t = local_t.clamp(part.start.min(part.stop), part.start.max(part.stop));
            let (mut rots, mut poss, raw_r) = sample_crab_raw(src, local_t);
            let (base_r, r0) = part_base_roots[pidx];
            let root = v3_add(base_r, v3_sub(raw_r, r0));

            // Cross-fade over TransitionTime from previous part end if pidx > 0
            if pidx > 0 && part.transition > 1e-4 {
                let dt = sec - part.at;
                if dt < part.transition {
                    let prev_part = &cspec.parts[pidx - 1];
                    let prev_src = &bank[&prev_part.key];
                    let (pr, pp, _) = sample_crab_raw(prev_src, prev_part.stop);
                    let w = (dt / part.transition).clamp(0.0, 1.0);
                    for b in 0..n_gu {
                        rots[b] = q_slerp(pr[b], rots[b], w);
                        poss[b] = v3_lerp(pp[b], poss[b], w);
                    }
                }
            }

            if let Some(prev_f) = q_out.last() {
                for b in 0..n_gu {
                    if q_dot(prev_f[b], rots[b]) < 0.0 {
                        rots[b] = [-rots[b][0], -rots[b][1], -rots[b][2], -rots[b][3]];
                    }
                }
            }
            q_out.push(rots);
            p_out.push(poss);
            r_out.push(root);
        }

        // Exact em151_02 root & DrillHit adjustments from sequences.py
        if let Some(seq_name) = cspec.sequence.as_deref() {
            if matches!(
                seq_name,
                "Attack_LeftClawMove" | "Attack_RightClawMove" | "LDash" | "RDash"
            ) {
                let last_x = r_out.last().unwrap()[0].abs();
                if last_x > 1e-4 {
                    let s = 165.0 / last_x;
                    for r in &mut r_out {
                        r[0] *= s;
                    }
                }
            } else if matches!(
                seq_name,
                "Attack_LeftClawMoveEnd"
                    | "Attack_LeftClawMoveEndClose"
                    | "Attack_RightClawMoveEnd"
                    | "Attack_RightClawMoveEndClose"
                    | "LDashEnd"
                    | "RDashEnd"
            ) {
                let sgn = r_out.last().unwrap()[0].signum();
                for (fi, r) in r_out.iter_mut().enumerate() {
                    let t = (fi as f32 / 26.0).min(1.0);
                    r[0] = sgn * 65.0 * t * (2.0 - t);
                }
            } else if seq_name.starts_with("TwiceHandAttack_") {
                let sgn = r_out.last().unwrap()[0].signum();
                for (fi, r) in r_out.iter_mut().enumerate() {
                    let t = ((fi as f32 - 40.0) / 38.0).clamp(0.0, 1.0);
                    r[0] = sgn * 128.0 * t * t * (3.0 - 2.0 * t);
                }
            } else if seq_name.starts_with("Attack_ThumpFast_") {
                let mx = r_out.iter().map(|r| r[0].abs()).fold(0.0f32, f32::max);
                if mx > 1e-4 {
                    let s = 195.0 / mx;
                    for r in &mut r_out {
                        r[0] *= s;
                    }
                }
            } else if matches!(seq_name, "Attack_DrillUpSlant" | "Attack_DrillUpSlantEx") {
                let last_z = r_out.last().unwrap()[2].abs();
                if last_z > 1e-4 {
                    let s = 850.0 / last_z;
                    for r in &mut r_out {
                        r[2] *= s;
                    }
                }
            }
            if seq_name == "DrillHit" && p_out.len() >= 79 {
                let start_y = p_out[0][0][1];
                let floor_y = p_out[78][0][1];
                for fi in 0..79 {
                    let t = fi as f32;
                    p_out[fi][0][1] = if fi < 10 {
                        start_y + (100.0 - start_y) * t / 10.0
                    } else {
                        let u = (t - 44.0) / 34.0;
                        100.0 + (floor_y - 100.0) * (t - 10.0) / 68.0 + 660.0 * (1.0 - u * u)
                    };
                }
            }
        }

        // Prepend 42-frame underground warning hold if needed
        if cspec.warning > 0 {
            let mut q_full = Vec::with_capacity(cspec.warning + q_out.len());
            let mut p_full = Vec::with_capacity(cspec.warning + p_out.len());
            let mut r_full = Vec::with_capacity(cspec.warning + r_out.len());
            for _ in 0..cspec.warning {
                q_full.push(q_out[0].clone());
                p_full.push(p_out[0].clone());
                r_full.push(r_out[0]);
            }
            q_full.extend(q_out);
            p_full.extend(p_out);
            r_full.extend(r_out);
            q_out = q_full;
            p_out = p_full;
            r_out = r_full;
        }

        let total_f = r_out.len();
        let mut tracks = Vec::with_capacity(1 + n_gu * 2);
        tracks.push(Track {
            bone: 255,
            usage: Usage::RootTranslation,
            samples: r_out.iter().map(|r| Vec4::new(r[0], 0.0, r[2], 0.0)).collect(),
        });
        for b in 0..n_gu {
            tracks.push(Track {
                bone: b as u8,
                usage: Usage::Rotation,
                samples: q_out.iter().map(|f| Vec4::from_array(f[b])).collect(),
            });
            tracks.push(Track {
                bone: b as u8,
                usage: Usage::Translation,
                samples: p_out
                    .iter()
                    .map(|f| Vec4::new(f[b][0], f[b][1], f[b][2], 0.0))
                    .collect(),
            });
        }
        lmt.clip(cspec.slot, total_f as u32, &tracks)?;
    }

    Ok(lmt.finish())
}
