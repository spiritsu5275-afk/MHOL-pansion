//! Legal MHOL client verification & zero-unpack archive reader supporting:
//! 1. Retail Tencent MHOL 2.0 IIPS `nifs` (`.ifs`) archives (`base_*.ifs`, `high_*.ifs`, `patch_*.ifs`)
//! 2. Standard CryEngine `.pak` (ZIP Stored + Deflate) archives (+ optional `pak_decrypt.json`)
//! 3. Unpacked MHOL client directories (`objects/characters/monster/...`)
//! Strictly verifies the user owns a legitimate local MHOL client without unpacking 15-30 GB to disk.
use crate::nifs::{NifsEntry, extract_nifs_entry, index_nifs_file};
use flate2::read::DeflateDecoder;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientKind {
    NifsArchive { ifs_count: usize, base_ifs_count: usize },
    PakArchive { pak_count: usize, encrypted_paks: usize },
    UnpackedDirectory,
    Hybrid { pak_count: usize, ifs_count: usize, encrypted_paks: usize },
}

#[derive(Debug, Clone)]
pub struct ClientProbe {
    pub kind: ClientKind,
    pub indexed_files: usize,
    pub verified_modules: Vec<String>,
    pub missing_by_module: Vec<(String, Vec<String>)>,
    pub has_unextracted_rar: bool,
    pub has_base_ifs: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PakDecryptConfig {
    #[serde(default)]
    pub xor_key_hex: Option<String>,
}

impl PakDecryptConfig {
    fn load_optional(root: &Path) -> Option<Self> {
        for candidate in [root.join("pak_decrypt.json"), PathBuf::from("pak_decrypt.json")] {
            if candidate.is_file() {
                if let Ok(raw) = fs::read_to_string(&candidate) {
                    if let Ok(cfg) = serde_json::from_str::<Self>(&raw) {
                        return Some(cfg);
                    }
                }
            }
        }
        None
    }

    fn xor_bytes(&self) -> Option<Vec<u8>> {
        let hex = self.xor_key_hex.as_deref()?.trim();
        if hex.is_empty() || !hex.len().is_multiple_of(2) {
            return None;
        }
        let mut out = Vec::with_capacity(hex.len() / 2);
        for pair in hex.as_bytes().chunks_exact(2) {
            let s = std::str::from_utf8(pair).ok()?;
            out.push(u8::from_str_radix(s, 16).ok()?);
        }
        Some(out)
    }
}

pub struct ClientIndex {
    entries: HashMap<String, SourceLoc>,
    pub pak_count: usize,
    pub ifs_count: usize,
    pub base_ifs_count: usize,
    pub encrypted_paks: usize,
    pub has_unextracted_rar: bool,
    decrypt_xor: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub enum SourceLoc {
    Disk(PathBuf),
    Nifs(NifsEntry),
    Pak {
        pak_path: PathBuf,
        local_header_offset: u64,
        compressed_size: u64,
        uncompressed_size: u64,
        method: u16,
        encrypted: bool,
    },
}

const MHO_ENC_HDR: [u8; 4] = [0xFF, 0xFF, 0x6D, 0x68];
const MHO_TBL0: [u8; 65] = [
    0x09, 0x40, 0x48, 0x19, 0xC1, 0x8F, 0x83, 0xF5, 0x60, 0x09, 0x6F, 0x14, 0x0F, 0xBE, 0x51, 0xEA,
    0x7A, 0x81, 0x08, 0xB4, 0x76, 0xB6, 0x1A, 0x91, 0x5A, 0x74, 0x70, 0xC9, 0xDD, 0x83, 0xE5, 0x04,
    0x9F, 0x48, 0xC8, 0x48, 0xA0, 0x9E, 0x9B, 0x8F, 0x8B, 0x0F, 0x9C, 0x01, 0x94, 0x34, 0x62, 0x29,
    0x99, 0xB7, 0xDC, 0x77, 0xFC, 0x87, 0xB2, 0x39, 0xFB, 0x8F, 0x6D, 0xD6, 0x51, 0x97, 0x6C, 0xD8,
    0x91,
];
const MHO_TBL1: [u8; 65] = [
    0xC7, 0xAB, 0x19, 0x5A, 0x77, 0x88, 0xFA, 0x21, 0xAB, 0x5D, 0x7D, 0x33, 0xAA, 0x3A, 0x75, 0x0A,
    0xF9, 0x7C, 0x76, 0xB6, 0x6A, 0xE3, 0x05, 0xD5, 0x77, 0xCF, 0xF2, 0xFB, 0x2D, 0xB2, 0x1B, 0x29,
    0x17, 0x50, 0x04, 0xDA, 0x4A, 0xC7, 0x8C, 0x31, 0x4A, 0x51, 0xA8, 0x3B, 0x9E, 0xE5, 0xDE, 0x4B,
    0x75, 0x7C, 0x47, 0x54, 0xFB, 0x03, 0x24, 0xA6, 0x13, 0x4A, 0xCB, 0xE9, 0x5E, 0x34, 0xE1, 0xA1,
    0x80,
];

/// Unwrap MHOL's `0xFF 0xFF 0x6D 0x68` ("ÿÿmh") encrypted envelope (used on retail `.caf` & `.xml` files).
fn maybe_decrypt_mho_envelope(raw: Vec<u8>) -> Vec<u8> {
    if raw.len() < 4 || raw[..4] != MHO_ENC_HDR {
        return raw;
    }
    let mut data = raw[4..].to_vec();
    let mut scratch = [0u8; 129];
    let mut offset = 0usize;
    let mut remaining = data.len();
    while remaining >= 129 {
        for i in 0..64 {
            scratch[i + 65] = data[offset + i] ^ MHO_TBL0[i];
        }
        for j in 0..65 {
            scratch[j] = data[offset + 64 + j] ^ MHO_TBL1[j];
        }
        data[offset..offset + 129].copy_from_slice(&scratch);
        offset += 129;
        remaining -= 129;
    }
    if remaining > 0 {
        if remaining <= 65 {
            for i in 0..remaining {
                scratch[i] = data[offset + i] ^ MHO_TBL1[i];
            }
        } else {
            let rot_len = remaining - 65;
            for i in 0..rot_len {
                scratch[i + 65] = data[offset + i] ^ MHO_TBL0[i];
            }
            for j in 0..65 {
                scratch[j] = data[offset + rot_len + j] ^ MHO_TBL1[j];
            }
        }
        data[offset..offset + remaining].copy_from_slice(&scratch[..remaining]);
    }
    data
}

fn norm(s: &str) -> String {
    s.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

fn read_u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn index_pak_file(pak_path: &Path, out: &mut HashMap<String, SourceLoc>) -> Result<bool, String> {
    let mut f = File::open(pak_path).map_err(|e| format!("open {}: {e}", pak_path.display()))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    if len < 22 {
        return Ok(false);
    }

    let tail_len = len.min(65557) as usize;
    f.seek(SeekFrom::End(-(tail_len as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0u8; tail_len];
    f.read_exact(&mut tail).map_err(|e| e.to_string())?;

    let mut eocd_pos = None;
    for i in (0..=tail_len - 22).rev() {
        if tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd_pos = Some(i);
            break;
        }
    }
    let Some(pos) = eocd_pos else {
        return Ok(true);
    };

    let cd_size = read_u32_le(&tail, pos + 12) as usize;
    let cd_offset = read_u32_le(&tail, pos + 16) as u64;
    if cd_offset + (cd_size as u64) > len {
        return Ok(true);
    }

    f.seek(SeekFrom::Start(cd_offset))
        .map_err(|e| e.to_string())?;
    let mut cd = vec![0u8; cd_size];
    f.read_exact(&mut cd).map_err(|e| e.to_string())?;

    let mut cur = 0usize;
    let mut any_encrypted = false;
    while cur + 46 <= cd.len() {
        if cd[cur..cur + 4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        let gp_flag = read_u16_le(&cd, cur + 8);
        let method = read_u16_le(&cd, cur + 10);
        let comp_size = read_u32_le(&cd, cur + 20) as u64;
        let uncomp_size = read_u32_le(&cd, cur + 24) as u64;
        let name_len = read_u16_le(&cd, cur + 28) as usize;
        let extra_len = read_u16_le(&cd, cur + 30) as usize;
        let comment_len = read_u16_le(&cd, cur + 32) as usize;
        let lfh_off = read_u32_le(&cd, cur + 42) as u64;
        let name_start = cur + 46;
        let name_end = name_start + name_len;
        if name_end > cd.len() {
            break;
        }
        let encrypted = (gp_flag & 1) != 0;
        if encrypted {
            any_encrypted = true;
        }
        if let Ok(raw_name) = std::str::from_utf8(&cd[name_start..name_end]) {
            let key = norm(raw_name);
            if !key.ends_with('/') {
                out.insert(
                    key,
                    SourceLoc::Pak {
                        pak_path: pak_path.to_path_buf(),
                        local_header_offset: lfh_off,
                        compressed_size: comp_size,
                        uncompressed_size: uncomp_size,
                        method,
                        encrypted,
                    },
                );
            }
        }
        cur = name_end + extra_len + comment_len;
    }
    Ok(any_encrypted)
}

fn ifs_sort_key(path: &Path) -> (u8, String) {
    let fname = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // Load order matching MHOL IIPSFileList: base_*.ifs -> high_*.ifs -> patch_*.ifs
    let tier = if fname.starts_with("base_") {
        0
    } else if fname.starts_with("high_") {
        1
    } else {
        2
    };
    (tier, fname)
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    idx: &mut ClientIndex,
    ifs_files: &mut Vec<PathBuf>,
) {
    if depth > 14 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_dir() {
            scan_dir(root, &p, depth + 1, idx, ifs_files);
        } else if ft.is_file() {
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "ifs" {
                ifs_files.push(p);
            } else if ext == "rar" || ext == "7z" {
                let len = ent.metadata().map(|m| m.len()).unwrap_or(0);
                if len > 1_000_000_000 {
                    idx.has_unextracted_rar = true;
                }
            } else if ext == "pak" {
                idx.pak_count += 1;
                if let Ok(enc) = index_pak_file(&p, &mut idx.entries) {
                    if enc {
                        idx.encrypted_paks += 1;
                    }
                }
            } else if matches!(
                ext.as_str(),
                "chr" | "cgf" | "dds" | "caf" | "xml" | "fsb" | "png" | "mtl"
            ) {
                if let Ok(rel) = p.strip_prefix(root) {
                    let full_key = norm(&rel.to_string_lossy());
                    idx.entries.insert(full_key.clone(), SourceLoc::Disk(p.clone()));
                    for anchor in ["objects/", "animations/", "sounds/", "libs/", "ui/"] {
                        if let Some(pos) = full_key.find(anchor) {
                            idx.entries
                                .entry(full_key[pos..].to_string())
                                .or_insert_with(|| SourceLoc::Disk(p.clone()));
                        }
                    }
                }
            }
        }
    }
}

impl ClientIndex {
    pub fn open(root: &Path) -> Result<Self, String> {
        if !root.is_dir() {
            return Err(format!("MHOL client path does not exist: {}", root.display()));
        }
        let decrypt_xor = PakDecryptConfig::load_optional(root).and_then(|c| c.xor_bytes());
        let mut idx = Self {
            entries: HashMap::new(),
            pak_count: 0,
            ifs_count: 0,
            base_ifs_count: 0,
            encrypted_paks: 0,
            has_unextracted_rar: false,
            decrypt_xor,
        };
        let mut ifs_files = Vec::new();
        scan_dir(root, root, 0, &mut idx, &mut ifs_files);

        // Index Tencent IIPS `.ifs` archives in canonical base -> high -> patch priority order
        ifs_files.sort_by_key(|p| ifs_sort_key(p));
        let mut nifs_map = HashMap::new();
        for ifs_path in &ifs_files {
            idx.ifs_count += 1;
            if ifs_path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().starts_with("base_"))
            {
                idx.base_ifs_count += 1;
            }
            let _ = index_nifs_file(ifs_path, &mut nifs_map);
        }
        for (k, entry) in nifs_map {
            // Loose unpacked disk files override .ifs if both exist
            idx.entries.entry(k).or_insert(SourceLoc::Nifs(entry));
        }

        Ok(idx)
    }

    fn locate(&self, logical_path: &str) -> Option<&SourceLoc> {
        let needle = norm(logical_path);
        if let Some(loc) = self.entries.get(&needle) {
            return Some(loc);
        }
        let suffix = format!("/{needle}");
        self.entries
            .iter()
            .find(|(k, _)| k.ends_with(&suffix))
            .map(|(_, v)| v)
    }

    pub fn has_asset(&self, logical_path: &str) -> bool {
        let needle = norm(logical_path);
        if self.entries.contains_key(&needle) {
            return true;
        }
        if needle.ends_with('/') {
            return self
                .entries
                .keys()
                .any(|k| k.starts_with(&needle) || k.contains(&format!("/{needle}")));
        }
        self.locate(logical_path).is_some()
    }

    pub fn list_matching(&self, prefix: &str, ext: &str) -> Vec<String> {
        let p = norm(prefix);
        let e = ext.to_ascii_lowercase();
        let mut out: Vec<String> = self
            .entries
            .keys()
            .filter(|k| (k.starts_with(&p) || k.contains(&format!("/{p}"))) && k.ends_with(&e))
            .cloned()
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Stream-read an asset directly from disk, Tencent `.ifs` (`nifs`), or CryEngine `.pak`,
    /// automatically unwrapping MHOL's `0xFF 0xFF 0x6D 0x68` encrypted file envelope (used on `.caf` & `.xml`).
    pub fn read_bytes(&self, logical_path: &str) -> Result<Vec<u8>, String> {
        let loc = self
            .locate(logical_path)
            .ok_or_else(|| format!("Asset not found in MHOL client: {logical_path}"))?;
        let raw = match loc {
            SourceLoc::Disk(p) => fs::read(p).map_err(|e| format!("read {}: {e}", p.display()))?,
            SourceLoc::Nifs(entry) => extract_nifs_entry(entry, logical_path)?,
            SourceLoc::Pak {
                pak_path,
                local_header_offset,
                compressed_size,
                uncompressed_size,
                method,
                encrypted,
            } => {
                if *encrypted && self.decrypt_xor.is_none() {
                    return Err(format!(
                        "Encrypted PAK entry {logical_path} in {} requires unpacked client or pak_decrypt.json",
                        pak_path.display()
                    ));
                }
                let mut f = File::open(pak_path)
                    .map_err(|e| format!("open {}: {e}", pak_path.display()))?;
                f.seek(SeekFrom::Start(*local_header_offset))
                    .map_err(|e| e.to_string())?;
                let mut lfh = [0u8; 30];
                f.read_exact(&mut lfh).map_err(|e| e.to_string())?;
                if lfh[0..4] != [0x50, 0x4b, 0x03, 0x04] {
                    return Err(format!("Invalid ZIP local header in {}", pak_path.display()));
                }
                let name_len = read_u16_le(&lfh, 26) as u64;
                let extra_len = read_u16_le(&lfh, 28) as u64;
                f.seek(SeekFrom::Current((name_len + extra_len) as i64))
                    .map_err(|e| e.to_string())?;
                let mut raw = vec![0u8; *compressed_size as usize];
                f.read_exact(&mut raw).map_err(|e| e.to_string())?;
                if *encrypted {
                    if let Some(key) = &self.decrypt_xor {
                        for (i, b) in raw.iter_mut().enumerate() {
                            *b ^= key[i % key.len()];
                        }
                    }
                }
                match *method {
                    0 => raw,
                    8 => {
                        let mut out = Vec::with_capacity(*uncompressed_size as usize);
                        let mut dec = DeflateDecoder::new(&raw[..]);
                        dec.read_to_end(&mut out)
                            .map_err(|e| format!("deflate {logical_path}: {e}"))?;
                        out
                    }
                    m => return Err(format!("Unsupported PAK compression method {m} for {logical_path}")),
                }
            }
        };
        Ok(maybe_decrypt_mho_envelope(raw))
    }

    pub fn probe(&self, selected_modules: &[(&str, &[&str])]) -> ClientProbe {
        let has_disk = self.entries.values().any(|v| matches!(v, SourceLoc::Disk(_)));
        let kind = match (self.ifs_count > 0, self.pak_count > 0, has_disk) {
            (true, false, false) => ClientKind::NifsArchive {
                ifs_count: self.ifs_count,
                base_ifs_count: self.base_ifs_count,
            },
            (false, true, false) => ClientKind::PakArchive {
                pak_count: self.pak_count,
                encrypted_paks: self.encrypted_paks,
            },
            (false, false, _) => ClientKind::UnpackedDirectory,
            _ => ClientKind::Hybrid {
                pak_count: self.pak_count,
                ifs_count: self.ifs_count,
                encrypted_paks: self.encrypted_paks,
            },
        };

        let mut verified = Vec::new();
        let mut missing_by_module = Vec::new();
        for (mod_id, reqs) in selected_modules {
            let mut missing = Vec::new();
            for r in *reqs {
                if !self.has_asset(r) {
                    missing.push((*r).to_string());
                }
            }
            if missing.is_empty() {
                verified.push((*mod_id).to_string());
            } else {
                missing_by_module.push(((*mod_id).to_string(), missing));
            }
        }

        ClientProbe {
            kind,
            indexed_files: self.entries.len(),
            verified_modules: verified,
            missing_by_module,
            has_unextracted_rar: self.has_unextracted_rar,
            has_base_ifs: self.base_ifs_count > 0,
        }
    }
}
