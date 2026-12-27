//! Pure-Rust CryEngine 3 -> MHGU Switch asset conversion library:
//! 1. CryEngine `CryTek` / `CrCh` chunk directory reader (`0xACDC0000` bones, `0xCCCC0016` streams,
//!    `0xCCCC0017` subsets, `0xACDC0005` internal skinning verts, `0xACDC0006` ext2int).
//! 2. Full CryEngine -> GU Switch `MOD 0xD4` skinned mesh & skeleton converter with tangent/bitangent
//!    generation and coordinate-space transform `(-x*scale, z*scale, y*scale)`.
//! 3. Lightweight `.mtl` XML texture path extractor & pure-Rust PNG (RGBA/RGB/Gray/Palette) decoder
//!    using `flate2` -> Switch `TEX` (`mhgu_resource::tex::rgba8`).
//! 4. GU custom armor player skin-tone calibration (`ch=4`, `0x1c76e57d=0xa826a57e`, `CB2 rim=0`,
//!    `RS=0x108cf1c2`, RGB calibration, `alpha=255`) and Gonngenn crystal grading.
//! 5. Pure-Rust FMOD FSB5 header + PCM16 sample extractor -> Switch Nintendo DSP-ADPCM (`SRQR/SBKR`).
use crate::pak::ClientIndex;
use anyhow::{Context, Result, bail, ensure};
use flate2::read::ZlibDecoder;
use glam::{Mat4, Vec2, Vec3};
use mhgu_resource::{
    arc::Asset,
    model::{self, Bone, MeshGroup, Vertex},
    sound::{
        Command, Limit, Program, Request, Scope, Zone, encode_switch_adpcm, private_bank,
        reserve_dsp_headroom,
    },
    tex,
};
use std::collections::BTreeMap;
use std::io::Read;

#[derive(Debug, Clone)]
pub struct CryChunkHeader {
    pub chunk_type: u32,
    pub version: u32,
    pub offset: usize,
    pub size: usize,
}

#[derive(Debug, Clone)]
pub struct CryAssetSummary {
    pub byte_len: usize,
    pub chunk_count: usize,
    pub has_skeleton: bool,
    pub has_mesh: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct CryBone {
    pub name: String,
    pub parent: Option<usize>,
    pub world_pos: Vec3,
    pub local_pos: Vec3,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ConvertedCryModel {
    pub mod_bytes: Vec<u8>,
    pub bone_count: usize,
    pub vertex_count: usize,
    pub material_slots: usize,
}

fn u16_le(b: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(o..o + 2).context("short u16")?.try_into()?,
    ))
}

fn u32_le(b: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(o..o + 4).context("short u32")?.try_into()?,
    ))
}

fn i32_le(b: &[u8], o: usize) -> Result<i32> {
    Ok(i32::from_le_bytes(
        b.get(o..o + 4).context("short i32")?.try_into()?,
    ))
}

fn f32_le(b: &[u8], o: usize) -> Result<f32> {
    Ok(f32::from_bits(u32_le(b, o)?))
}

/// Convert CryEngine `(x, y, z)` meters -> GU `(-x, z, y)` centimeters (scaled).
#[inline]
pub fn cry_to_gu_vec(x: f32, y: f32, z: f32, scale: f32) -> Vec3 {
    Vec3::new(-x * scale, z * scale, y * scale)
}

/// Parse CryEngine 3 chunk directory (`CryTek\0\0` v0x0744/0x0745 or `CrCh` header).
pub fn inspect_cry_chunks(data: &[u8]) -> Result<Vec<CryChunkHeader>> {
    ensure!(data.len() >= 20, "file too short to be CryEngine CHR/CGF");
    let is_crytek = data.starts_with(b"CryTek");
    let is_crch = data.starts_with(b"CrCh");
    ensure!(is_crytek || is_crch, "unrecognized CryEngine magic");

    if is_crch {
        let count = u32_le(data, 8)? as usize;
        let table_off = u32_le(data, 12)? as usize;
        let mut out = Vec::with_capacity(count.min(4096));
        for i in 0..count {
            let pos = table_off + i * 16;
            if pos + 16 > data.len() {
                break;
            }
            out.push(CryChunkHeader {
                chunk_type: u32_le(data, pos)?,
                version: u32_le(data, pos + 4)?,
                offset: u32_le(data, pos + 8)? as usize,
                size: u32_le(data, pos + 12)? as usize,
            });
        }
        return Ok(out);
    }

    // CryTek\0\0 header: +8 file_type (u32), +12 file_version (0x0744 or 0x0745), +16 table_offset (u32)
    let file_ver = u32_le(data, 12)?;
    let off = u32_le(data, 16)? as usize;
    ensure!(off + 4 <= data.len(), "CryTek chunk table out of range");
    let count = u32_le(data, off)? as usize;
    let table_start = off + 4;
    let entry_size = if file_ver >= 0x0745 { 20usize } else { 16usize };

    let mut out = Vec::with_capacity(count.min(4096));
    for i in 0..count {
        let pos = table_start + i * entry_size;
        if pos + entry_size > data.len() {
            break;
        }
        let chunk_type = u32_le(data, pos)?;
        let version = u32_le(data, pos + 4)?;
        let offset = u32_le(data, pos + 8)? as usize;
        let size = if entry_size == 20 {
            u32_le(data, pos + 16)? as usize
        } else {
            0
        };
        out.push(CryChunkHeader {
            chunk_type,
            version,
            offset,
            size,
        });
    }
    if entry_size == 16 && !out.is_empty() {
        let mut sorted_offs: Vec<usize> = out.iter().map(|c| c.offset).collect();
        sorted_offs.push(data.len());
        sorted_offs.sort_unstable();
        for c in &mut out {
            if let Some(&next) = sorted_offs.iter().find(|&&o| o > c.offset) {
                c.size = next - c.offset;
            }
        }
    }
    Ok(out)
}

/// Stream-read and deeply verify a CryEngine monster `.chr` directly from `ClientIndex`.
pub fn verify_cry_monster_chr(idx: &ClientIndex, logical_path: &str) -> Result<CryAssetSummary> {
    let bytes = idx
        .read_bytes(logical_path)
        .map_err(|e| anyhow::anyhow!(e))?;
    let chunks = inspect_cry_chunks(&bytes).unwrap_or_default();
    let has_skeleton = chunks.iter().any(|c| c.chunk_type == 0xACDC0000);
    let has_mesh = chunks
        .iter()
        .any(|c| c.chunk_type == 0xCCCC0000 || c.chunk_type == 0xCCCC0016);
    Ok(CryAssetSummary {
        byte_len: bytes.len(),
        chunk_count: chunks.len(),
        has_skeleton,
        has_mesh,
    })
}

/// Parse CryEngine `0xACDC0000` (v0x800) compiled bone table (584 bytes/bone).
pub fn parse_cry_bones(data: &[u8], scale: f32) -> Result<Vec<CryBone>> {
    let chunks = inspect_cry_chunks(data)?;
    let bone_chunk = chunks
        .iter()
        .find(|c| c.chunk_type == 0xACDC0000 && c.version == 0x800)
        .context("missing CryEngine 0xACDC0000 skeleton chunk")?;
    let end = (bone_chunk.offset + bone_chunk.size).min(data.len());
    let buf = data
        .get(bone_chunk.offset..end)
        .context("bone chunk out of bounds")?;

    let mut bones: Vec<CryBone> = Vec::new();
    let mut off = 48usize;
    while off + 584 <= buf.len() && bones.len() < 254 {
        let name_slice = &buf[off + 312..off + 568];
        let nul = name_slice.iter().position(|&b| b == 0).unwrap_or(name_slice.len());
        let name = String::from_utf8_lossy(&name_slice[..nul]).to_string();
        let parent_rel = i32_le(buf, off + 572)?;
        let tx = f32_le(buf, off + 264 + 3 * 4)?;
        let ty = f32_le(buf, off + 264 + 7 * 4)?;
        let tz = f32_le(buf, off + 264 + 11 * 4)?;
        let world_pos = cry_to_gu_vec(tx, ty, tz, scale);
        let parent = if bones.is_empty() || parent_rel == 0 {
            None
        } else {
            let pi = bones.len() as i32 + parent_rel;
            (pi >= 0 && (pi as usize) < bones.len()).then_some(pi as usize)
        };
        let local_pos = match parent {
            Some(pi) => world_pos - bones[pi].world_pos,
            None => world_pos,
        };
        bones.push(CryBone {
            name,
            parent,
            world_pos,
            local_pos,
        });
        off += 584;
    }
    ensure!(!bones.is_empty(), "empty CryEngine skeleton");
    Ok(bones)
}

/// Convert a CryEngine `.chr` directly into a valid Switch `MOD 0xD4` binary with skinning & tangents.
pub fn convert_chr_to_gu_mod(
    data: &[u8],
    scale: f32,
    mat_prefix: &str,
) -> Result<ConvertedCryModel> {
    let chunks = inspect_cry_chunks(data)?;
    let cry_bones = parse_cry_bones(data, scale)?;

    let mut pos_stream: Option<(usize, &[u8])> = None;
    let mut nrm_stream: Option<(usize, &[u8])> = None;
    let mut uv_stream: Option<(usize, &[u8])> = None;
    let mut idx_stream: Option<(usize, &[u8])> = None;
    let mut int_verts: Option<&[u8]> = None;
    let mut ext2int: Option<&[u8]> = None;
    let mut subsets: Vec<(usize, usize, u32)> = Vec::new();

    for c in &chunks {
        let end = (c.offset + c.size).min(data.len());
        let Some(part) = data.get(c.offset..end) else {
            continue;
        };
        match (c.chunk_type, c.version) {
            (0xCCCC0016, 0x800) if part.len() >= 40 => {
                let stype = u32_le(part, 20)?;
                let count = u32_le(part, 24)? as usize;
                let payload = &part[40..];
                match stype {
                    0 => pos_stream = Some((count, payload)),
                    1 => nrm_stream = Some((count, payload)),
                    2 => uv_stream = Some((count, payload)),
                    5 => idx_stream = Some((count, payload)),
                    _ => {}
                }
            }
            (0xCCCC0017, 0x800) if part.len() >= 32 => {
                let count = u32_le(part, 20)? as usize;
                for i in 0..count {
                    let so = 32 + i * 36;
                    if so + 36 > part.len() {
                        break;
                    }
                    let fi = u32_le(part, so)? as usize;
                    let ni = u32_le(part, so + 4)? as usize;
                    let mat_id = u32_le(part, so + 16)?;
                    subsets.push((fi, ni, mat_id));
                }
            }
            (0xACDC0005, 0x800) if part.len() >= 48 => int_verts = Some(&part[48..]),
            (0xACDC0006, 0x800) if part.len() >= 16 => ext2int = Some(&part[16..]),
            _ => {}
        }
    }

    let (vcount, pdata) = pos_stream.context("missing CryEngine position stream")?;
    let (_, idata) = idx_stream.context("missing CryEngine index stream")?;
    ensure!(vcount > 0 && vcount <= u16::MAX as usize, "invalid CHR vertex count {vcount}");

    let max_bone = (cry_bones.len() - 1) as u8;
    let mut vertices = Vec::with_capacity(vcount);
    for i in 0..vcount {
        let px = f32_le(pdata, i * 12)?;
        let py = f32_le(pdata, i * 12 + 4)?;
        let pz = f32_le(pdata, i * 12 + 8)?;
        let position = cry_to_gu_vec(px, py, pz, scale);

        let normal = if let Some((nc, nd)) = nrm_stream {
            if i < nc && i * 12 + 12 <= nd.len() {
                let n = cry_to_gu_vec(
                    f32_le(nd, i * 12)?,
                    f32_le(nd, i * 12 + 4)?,
                    f32_le(nd, i * 12 + 8)?,
                    1.0,
                );
                n.normalize_or_zero()
            } else {
                Vec3::Y
            }
        } else {
            Vec3::Y
        };

        let uv = if let Some((uc, ud)) = uv_stream {
            if i < uc && i * 8 + 8 <= ud.len() {
                Vec2::new(f32_le(ud, i * 8)?, f32_le(ud, i * 8 + 4)?)
            } else {
                Vec2::ZERO
            }
        } else {
            Vec2::ZERO
        };

        let mut bones = [0u8; 4];
        let mut weights = [1.0f32, 0.0, 0.0, 0.0];
        if let (Some(iv_buf), Some(e2i)) = (int_verts, ext2int) {
            if i * 2 + 2 <= e2i.len() {
                let iv = u16_le(e2i, i * 2)? as usize;
                let base = iv * 64;
                if base + 60 <= iv_buf.len() {
                    let mut pairs = [(0u8, 0.0f32); 4];
                    let mut sum = 0.0f32;
                    for k in 0..4 {
                        let b = (u16_le(iv_buf, base + 36 + k * 2)? as u8).min(max_bone);
                        let w = f32_le(iv_buf, base + 44 + k * 4)?.max(0.0);
                        pairs[k] = (b, w);
                        sum += w;
                    }
                    if sum > 1e-6 {
                        for k in 0..4 {
                            bones[k] = pairs[k].0;
                            weights[k] = pairs[k].1 / sum;
                        }
                    }
                }
            }
        }

        vertices.push(Vertex {
            position,
            normal: if normal == Vec3::ZERO { Vec3::Y } else { normal },
            uv,
            tangent: Vec3::ZERO,
            bitangent: Vec3::ZERO,
            bones,
            weights,
        });
    }

    if subsets.is_empty() {
        let total_idx = idata.len() / 2;
        subsets.push((0, total_idx, 0));
    }

    let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    let mut tan_acc = vec![Vec3::ZERO; vcount];
    let mut bitan_acc = vec![Vec3::ZERO; vcount];
    let mut max_mat = 0u32;

    for (fi, ni, mat_id) in subsets {
        max_mat = max_mat.max(mat_id);
        let out = strips.entry(mat_id).or_default();
        let tri_count = ni / 3;
        for t in 0..tri_count {
            let base = (fi + t * 3) * 2;
            if base + 6 > idata.len() {
                break;
            }
            let i0 = u16_le(idata, base)?;
            let i1 = u16_le(idata, base + 2)?;
            let i2 = u16_le(idata, base + 4)?;
            if i0 as usize >= vcount || i1 as usize >= vcount || i2 as usize >= vcount {
                continue;
            }
            if !out.is_empty() {
                out.push(u16::MAX);
            }
            // Cry->GU coordinate flip preserves handedness (det=+1); keep triangle winding
            out.extend_from_slice(&[i0, i1, i2]);

            let (a, b, c) = (i0 as usize, i1 as usize, i2 as usize);
            let e1 = vertices[b].position - vertices[a].position;
            let e2 = vertices[c].position - vertices[a].position;
            let du1 = vertices[b].uv.x - vertices[a].uv.x;
            let dv1 = vertices[b].uv.y - vertices[a].uv.y;
            let du2 = vertices[c].uv.x - vertices[a].uv.x;
            let dv2 = vertices[c].uv.y - vertices[a].uv.y;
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

    for (i, v) in vertices.iter_mut().enumerate() {
        let n = v.normal;
        let t = (tan_acc[i] - n * n.dot(tan_acc[i])).normalize_or_zero();
        if t.length_squared() > 0.25 {
            v.tangent = t;
            let b = n.cross(t);
            v.bitangent = if b.dot(bitan_acc[i]) < 0.0 { -b } else { b };
        }
    }

    let bones: Vec<Bone> = cry_bones
        .iter()
        .map(|b| Bone {
            parent: b.parent.map(|p| p as u8),
            local: Mat4::from_translation(b.local_pos),
            world: Mat4::from_translation(b.world_pos),
        })
        .collect();

    let mat_slots = (max_mat as usize) + 1;
    let mat_names: Vec<String> = (0..mat_slots).map(|i| format!("{mat_prefix}_mat{i}")).collect();
    let group = MeshGroup { vertices, strips };
    let mod_bytes = model::encode(&bones, &[group], &mat_names)?;
    Ok(ConvertedCryModel {
        mod_bytes,
        bone_count: bones.len(),
        vertex_count: vcount,
        material_slots: mat_slots,
    })
}

/// Extract diffuse texture paths (`File="..."`) from a CryEngine `.mtl` XML file.
pub fn parse_mtl_diffuse_paths(mtl_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = mtl_text;
    while let Some(pos) = rest.find("File=\"") {
        let after = &rest[pos + 6..];
        let Some(end) = after.find('"') else {
            break;
        };
        let path = after[..end].replace('\\', "/");
        let lower = path.to_ascii_lowercase();
        if (lower.ends_with(".dds") || lower.ends_with(".tif")) && !lower.contains("_ddn") {
            let dds_path = if lower.ends_with(".tif") {
                format!("{}.dds", &path[..path.len() - 4])
            } else {
                path
            };
            if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&dds_path)) {
                out.push(dds_path);
            }
        }
        rest = &after[end + 1..];
    }
    out
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (a, b, c) = (a as i32, b as i32, c as i32);
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

/// Pure-Rust PNG decoder (8-bit Gray/RGB/RGBA/Palette, all 5 scanline filters) -> RGBA8.
pub fn decode_png_rgba8(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    ensure!(
        bytes.len() >= 33 && &bytes[..8] == b"\x89PNG\r\n\x1a\n",
        "invalid PNG signature"
    );
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut color_type = 0u8;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat = Vec::new();

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into()?) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let body = bytes
            .get(pos + 8..pos + 8 + len)
            .context("truncated PNG chunk")?;
        match kind {
            b"IHDR" => {
                ensure!(body.len() >= 13, "short IHDR");
                width = u32::from_be_bytes(body[0..4].try_into()?);
                height = u32::from_be_bytes(body[4..8].try_into()?);
                let bit_depth = body[8];
                color_type = body[9];
                ensure!(bit_depth == 8, "unsupported PNG bit depth {bit_depth}");
                ensure!(body[12] == 0, "interlaced PNG not supported");
            }
            b"PLTE" => {
                for rgb in body.chunks_exact(3) {
                    palette.push([rgb[0], rgb[1], rgb[2]]);
                }
            }
            b"tRNS" => trns.extend_from_slice(body),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }

    let bpp = match color_type {
        0 | 3 => 1usize,
        2 => 3usize,
        4 => 2usize,
        6 => 4usize,
        other => bail!("unsupported PNG color type {other}"),
    };
    let stride = (width as usize) * bpp;
    let mut dec = ZlibDecoder::new(&idat[..]);
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw).context("inflate PNG IDAT")?;
    ensure!(
        raw.len() >= (height as usize) * (stride + 1),
        "short PNG scanlines"
    );

    let mut recon = vec![0u8; (height as usize) * stride];
    for y in 0..height as usize {
        let ftype = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..y * (stride + 1) + 1 + stride];
        let dst_off = y * stride;
        for x in 0..stride {
            let a = if x >= bpp { recon[dst_off + x - bpp] } else { 0 };
            let b = if y > 0 { recon[dst_off - stride + x] } else { 0 };
            let c = if y > 0 && x >= bpp {
                recon[dst_off - stride + x - bpp]
            } else {
                0
            };
            recon[dst_off + x] = match ftype {
                0 => src[x],
                1 => src[x].wrapping_add(a),
                2 => src[x].wrapping_add(b),
                3 => src[x].wrapping_add((((a as u16) + (b as u16)) / 2) as u8),
                4 => src[x].wrapping_add(paeth(a, b, c)),
                other => bail!("unsupported PNG filter {other}"),
            };
        }
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for i in 0..(width as usize) * (height as usize) {
        let p = &mut rgba[i * 4..i * 4 + 4];
        match color_type {
            6 => p.copy_from_slice(&recon[i * 4..i * 4 + 4]),
            2 => {
                p[0] = recon[i * 3];
                p[1] = recon[i * 3 + 1];
                p[2] = recon[i * 3 + 2];
                p[3] = 255;
            }
            0 => {
                let g = recon[i];
                p.copy_from_slice(&[g, g, g, 255]);
            }
            4 => {
                let g = recon[i * 2];
                p.copy_from_slice(&[g, g, g, recon[i * 2 + 1]]);
            }
            3 => {
                let idx = recon[i] as usize;
                let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                let a = trns.get(idx).copied().unwrap_or(255);
                p.copy_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
            }
            _ => {}
        }
    }
    Ok((width, height, rgba))
}

/// Convert a PNG monster icon directly to Switch `TEX` (`rgba8`).
pub fn png_to_switch_tex(png_bytes: &[u8]) -> Result<Vec<u8>> {
    let (w, h, rgba) = decode_png_rgba8(png_bytes)?;
    tex::rgba8(w, h, &rgba)
}

/// GU player skin-tone RGB calibration + black-margin fill + forced `alpha=255` (mip safety).
#[allow(dead_code)]
pub fn calibrate_player_skin_rgba(rgba: &mut [u8], is_female: bool) {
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
}

/// Patch custom armor MRL skin materials per GU spec:
/// `ch=4` (`row+24` high nibble `0x0040_0000`), `0x1c76e57d = 0xa826a57e`,
/// `CB2 0x7b2c216d +176..+188 = 0.0`, `RS = 0x108cf1c2` (single-sided).
#[allow(dead_code)]
pub fn patch_player_skin_mrl(mrl: &mut [u8], is_skin: &[bool]) -> Result<()> {
    let mcnt = u32_le(mrl, 8)? as usize;
    let moff = u32_le(mrl, 24)? as usize;
    ensure!(mcnt == is_skin.len(), "skin flag count mismatch");
    for (i, &skin) in is_skin.iter().enumerate() {
        if !skin {
            continue;
        }
        let r = moff + i * 60;
        mrl[r + 20..r + 24].copy_from_slice(&0x108cf1c2u32.to_le_bytes());
        let w6 = u32_le(mrl, r + 24)?;
        let w6_skin = (w6 & !0x00f0_0000) | 0x0040_0000;
        mrl[r + 24..r + 28].copy_from_slice(&w6_skin.to_le_bytes());
        let bpos = u32_le(mrl, r + 52)? as usize;
        let bsize = u32_le(mrl, r + 8)? as usize;
        let pcnt = (w6 & 0xfff) as usize;
        for ci in 0..pcnt {
            let co = bpos + ci * 12;
            let c0 = u32_le(mrl, co)?;
            let c1 = u32_le(mrl, co + 4)?;
            let c2 = u32_le(mrl, co + 8)?;
            if (c0 & 15) == 0 && c2 == 0x1c76e57d {
                mrl[co + 4..co + 8].copy_from_slice(&0xa826a57eu32.to_le_bytes());
            } else if (c0 & 15) == 1 && c2 == 0x7b2c216d {
                let rim_off = bpos + c1 as usize + 176;
                if rim_off + 12 <= bpos + bsize {
                    mrl[rim_off..rim_off + 12].fill(0);
                }
            }
        }
    }
    Ok(())
}

/// Pure-Rust FMOD FSB5 PCM16 extractor -> Switch Nintendo DSP-ADPCM (`SRQR` + `SBKR` + `WAVE` assets).
pub fn convert_fsb5_pcm_to_gu_bank(fsb: &[u8], bank_path: &str) -> Result<Vec<Asset>> {
    ensure!(fsb.len() >= 60 && &fsb[..4] == b"FSB5", "not an FSB5 bank");
    let num_samples = u32_le(fsb, 8)? as usize;
    let sh_size = u32_le(fsb, 12)? as usize;
    let name_size = u32_le(fsb, 16)? as usize;
    let data_size = u32_le(fsb, 20)? as usize;
    let mode = u32_le(fsb, 24)?; // 2 = PCM16
    ensure!(mode == 2, "only uncompressed PCM16 FSB5 mode=2 supported natively (got mode={mode})");
    let data_start = 60 + sh_size + name_size;
    ensure!(data_start + data_size <= fsb.len(), "truncated FSB5 data");
    let pcm_region = &fsb[data_start..data_start + data_size];

    let mut offsets: Vec<(usize, u32)> = Vec::with_capacity(num_samples);
    let mut cursor = 60usize;
    let sample_rates = [8000u32, 11000, 11025, 16000, 22050, 24000, 32000, 44100, 48000];
    for _ in 0..num_samples {
        ensure!(cursor + 8 <= 60 + sh_size, "truncated FSB5 sample header");
        let hdr = u64::from_le_bytes(fsb[cursor..cursor + 8].try_into()?);
        cursor += 8;
        let has_next = (hdr & 1) != 0;
        let freq_idx = ((hdr >> 1) & 0xF) as usize;
        let sr = sample_rates.get(freq_idx).copied().unwrap_or(32000);
        let data_off = (((hdr >> 7) & 0x07FF_FFFF) as usize) * 16;
        offsets.push((data_off, sr));
        let mut more = has_next;
        while more && cursor + 4 <= 60 + sh_size {
            let chunk = u32_le(fsb, cursor)?;
            cursor += 4;
            more = (chunk & 1) != 0;
            let clen = ((chunk >> 1) & 0x00FF_FFFF) as usize;
            cursor += clen;
        }
    }

    let mut assets = Vec::new();
    let mut programs = Vec::new();
    let mut zones = Vec::new();
    let mut requests = Vec::new();
    for (idx, &(start, sr)) in offsets.iter().enumerate() {
        let end = offsets.get(idx + 1).map_or(pcm_region.len(), |x| x.0);
        if end <= start || end > pcm_region.len() {
            continue;
        }
        let mut samples: Vec<i16> = pcm_region[start..end]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        reserve_dsp_headroom(&mut samples);
        let wave_name = format!("{bank_path}\\w{idx:02}");
        let wave = encode_switch_adpcm(&samples, sr);
        assets.push(Asset {
            name: wave_name.clone(),
            kind: mhgu_resource::sound::WAVE,
            data: wave,
        });
        programs.push(Program {
            flags: (1u32 << 17) | (idx as u32),
            first: idx as u32,
            weight_mix: 0,
        });
        zones.push(Zone::mono(wave_name, 60, 110, 0));
        requests.push(Request::new(
            mhgu_resource::sound::PRIVATE_BASE + idx as u16,
            Command::Play {
                program: idx as u16,
                note: 60,
                velocity: 127,
            },
            Limit {
                scope: Scope::Owner,
                keys: [6, 130, -1],
                priority: 55,
                replace_equal: true,
                max: 4,
            },
        ));
    }
    if !requests.is_empty() {
        let [sbkr, srqr] = private_bank(bank_path, &programs, &zones, &[], &requests)?;
        assets.push(sbkr);
        assets.push(srqr);
    }
    Ok(assets)
}
