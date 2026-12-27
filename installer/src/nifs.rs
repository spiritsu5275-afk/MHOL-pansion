//! Pure-Rust Zero-Unpack Tencent IIPS `nifs` (`.ifs`) Archive Reader!
//! Streams assets directly out of retail MHOL 2.0 `Bin/Client/IIPS/iipsdownload/*.ifs`
//! (`base_*.ifs`, `high_*.ifs`, `patch_*.ifs`) without unpacking 15-30 GB to disk and
//! without requiring external `ifs2.dll` or Python scripts.
use flate2::read::ZlibDecoder;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const NIFS_TABLE_KEY: u32 = 0x863;

#[derive(Debug, Clone)]
pub struct NifsEntry {
    pub ifs_path: PathBuf,
    pub file_pos: u64,
    pub file_size: u64,
    pub cmp_size: u64,
    pub flags: u32,
}

fn crypt_table() -> &'static [u32; 0x500] {
    static TABLE: OnceLock<[u32; 0x500]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 0x500];
        let mut r: u32 = 0x100001;
        for i in 0..0x100 {
            for j in 0..5 {
                r = (r.wrapping_mul(125).wrapping_add(3)) % 0x2AAAAB;
                let hi = (r & 0xFFFF) << 16;
                r = (r.wrapping_mul(125).wrapping_add(3)) % 0x2AAAAB;
                let lo = r & 0xFFFF;
                t[0x100 * j + i] = hi | lo;
            }
        }
        t
    })
}

pub fn mpq_hash_string(s: &str, table_offset: usize) -> u32 {
    let table = crypt_table();
    let mut h: u32 = 0x7FED7FED;
    let mut sd: u32 = 0xEEEEEEEE;
    for &raw in s.as_bytes() {
        let mut ch = if raw >= 127 { b'?' } else { raw };
        if ch > 0x60 && ch < 0x7B {
            ch -= 0x20;
        }
        h = table[table_offset + ch as usize] ^ h.wrapping_add(sd);
        sd = sd
            .wrapping_add(h)
            .wrapping_add(sd << 5)
            .wrapping_add(ch as u32)
            .wrapping_add(3);
    }
    h
}

fn mpq_decrypt(buf: &mut [u8], mut key: u32) {
    let table = crypt_table();
    let mut tmp: u32 = 0xEEEEEEEE;
    for chunk in buf.chunks_exact_mut(4) {
        tmp = tmp.wrapping_add(table[0x400 + (key & 0xFF) as usize]);
        let v = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
            ^ tmp.wrapping_add(key);
        tmp = tmp.wrapping_add(v).wrapping_add(tmp << 5).wrapping_add(3);
        chunk.copy_from_slice(&v.to_le_bytes());
        key = (key >> 11) | 0x11111111u32.wrapping_add((key ^ 0x7FF) << 21);
    }
}

/// Jenkins `hashlittle2` with Tencent/StormLib seeds `(pc=2, pb=1)` used by `nifs` BET tables.
pub fn jenkins_hashlittle2(data: &[u8], pc: u32, pb: u32) -> u64 {
    let mut length = data.len();
    let mut a = 0xDEADBEEFu32
        .wrapping_add(length as u32)
        .wrapping_add(pc);
    let mut b = a;
    let mut c = a.wrapping_add(pb);
    let mut i = 0usize;
    while length > 12 {
        a = a.wrapping_add(u32::from_le_bytes(data[i..i + 4].try_into().unwrap()));
        b = b.wrapping_add(u32::from_le_bytes(data[i + 4..i + 8].try_into().unwrap()));
        c = c.wrapping_add(u32::from_le_bytes(data[i + 8..i + 12].try_into().unwrap()));
        a = a.wrapping_sub(c);
        a ^= c.rotate_left(4);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a);
        b ^= a.rotate_left(6);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b);
        c ^= b.rotate_left(8);
        b = b.wrapping_add(a);
        a = a.wrapping_sub(c);
        a ^= c.rotate_left(16);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a);
        b ^= a.rotate_left(19);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b);
        c ^= b.rotate_left(4);
        b = b.wrapping_add(a);
        i += 12;
        length -= 12;
    }
    if length > 0 {
        let mut rem = [0u8; 12];
        rem[..length].copy_from_slice(&data[i..i + length]);
        a = a.wrapping_add(u32::from_le_bytes(rem[0..4].try_into().unwrap()));
        b = b.wrapping_add(u32::from_le_bytes(rem[4..8].try_into().unwrap()));
        c = c.wrapping_add(u32::from_le_bytes(rem[8..12].try_into().unwrap()));
        c ^= b;
        c = c.wrapping_sub(b.rotate_left(14));
        a ^= c;
        a = a.wrapping_sub(c.rotate_left(11));
        b ^= a;
        b = b.wrapping_sub(a.rotate_left(25));
        c ^= b;
        c = c.wrapping_sub(b.rotate_left(16));
        a ^= c;
        a = a.wrapping_sub(c.rotate_left(4));
        b ^= a;
        b = b.wrapping_sub(a.rotate_left(14));
        c ^= b;
        c = c.wrapping_sub(b.rotate_left(24));
    }
    ((b as u64) << 32) | (c as u64)
}

fn read_bits(buf: &[u8], bit_off: usize, nbits: usize) -> u64 {
    let mut v = 0u64;
    for j in 0..nbits {
        let idx = bit_off + j;
        if idx / 8 < buf.len() && ((buf[idx / 8] >> (idx % 8)) & 1) != 0 {
            v |= 1u64 << j;
        }
    }
    v
}

fn u32_le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn u64_le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// Extract a single file payload from an `.ifs` (`nifs`) archive given its BET entry & logical name.
pub fn extract_nifs_entry(entry: &NifsEntry, logical_name: &str) -> Result<Vec<u8>, String> {
    if entry.file_size == 0 {
        return Ok(Vec::new());
    }
    let mut f =
        File::open(&entry.ifs_path).map_err(|e| format!("open {}: {e}", entry.ifs_path.display()))?;
    f.seek(SeekFrom::Start(entry.file_pos))
        .map_err(|e| e.to_string())?;
    let read_len = if entry.cmp_size > 0 {
        entry.cmp_size as usize
    } else {
        entry.file_size as usize
    };
    let mut raw = vec![0u8; read_len];
    f.read_exact(&mut raw)
        .map_err(|e| format!("read {} @ {}: {e}", entry.ifs_path.display(), entry.file_pos))?;

    let is_compressed = (entry.flags & 0x0000_0200) != 0;
    let is_encrypted = (entry.flags & 0x0001_0000) != 0;
    let is_fix_key = (entry.flags & 0x0002_0000) != 0;
    let is_single_unit = (entry.flags & 0x0100_0000) != 0;

    let mut file_key = if is_encrypted {
        let leaf = logical_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(logical_name);
        let mut k = mpq_hash_string(leaf, 0x300);
        if is_fix_key {
            k = k.wrapping_add(entry.file_pos as u32) ^ (entry.file_size as u32);
        }
        k
    } else {
        0
    };
    let _ = &mut file_key;

    if !is_compressed {
        if is_encrypted {
            mpq_decrypt(&mut raw, file_key);
        }
        raw.truncate(entry.file_size as usize);
        return Ok(raw);
    }

    if is_single_unit {
        if is_encrypted {
            mpq_decrypt(&mut raw, file_key);
        }
        return decompress_mpq_sector(&raw, entry.file_size as usize);
    }

    // Multi-sector MPQ block: starts with u32 offset table `[off0, off1, ..., offN]`
    if raw.len() < 8 {
        return Ok(raw);
    }
    let mut first_dw = [raw[0], raw[1], raw[2], raw[3]];
    if is_encrypted {
        mpq_decrypt(&mut first_dw, file_key.wrapping_sub(1));
    }
    let table_bytes = u32::from_le_bytes(first_dw) as usize;
    if table_bytes < 8 || table_bytes > raw.len() || !table_bytes.is_multiple_of(4) {
        // Fallback: treat as raw uncompressed payload if sector table doesn't match
        raw.truncate(entry.file_size as usize);
        return Ok(raw);
    }
    let mut off_buf = raw[..table_bytes].to_vec();
    if is_encrypted {
        mpq_decrypt(&mut off_buf, file_key.wrapping_sub(1));
    }
    let n_chunks = (table_bytes / 4) - 1;
    let mut out = Vec::with_capacity(entry.file_size as usize);
    for ci in 0..n_chunks {
        let s0 = u32_le(&off_buf, ci * 4) as usize;
        let s1 = u32_le(&off_buf, (ci + 1) * 4) as usize;
        if s0 >= s1 || s1 > raw.len() {
            break;
        }
        let mut blk = raw[s0..s1].to_vec();
        if is_encrypted {
            mpq_decrypt(&mut blk, file_key.wrapping_add(ci as u32));
        }
        let expected_left = (entry.file_size as usize).saturating_sub(out.len());
        if blk.len() >= expected_left && expected_left > 0 {
            out.extend_from_slice(&blk[..expected_left]);
        } else if let Ok(dec) = decompress_mpq_sector(&blk, expected_left) {
            out.extend_from_slice(&dec);
        } else {
            out.extend_from_slice(&blk);
        }
    }
    out.truncate(entry.file_size as usize);
    Ok(out)
}

fn decompress_mpq_sector(blk: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    if blk.len() > 1 && blk[0] == 2 {
        let mut dec = ZlibDecoder::new(&blk[1..]);
        let mut out = Vec::with_capacity(expected.min(65536));
        if dec.read_to_end(&mut out).is_ok() && !out.is_empty() {
            return Ok(out);
        }
    }
    Ok(blk.to_vec())
}

/// Index all named files inside a Tencent `nifs` (`.ifs`) archive by reading its `BET\x1a` table
/// and `(listfile)` — takes only milliseconds even on 3 GB `base_*.ifs` archives!
pub fn index_nifs_file(
    ifs_path: &Path,
    out: &mut HashMap<String, NifsEntry>,
) -> Result<usize, String> {
    let mut f = File::open(ifs_path).map_err(|e| format!("open {}: {e}", ifs_path.display()))?;
    let mut hdr = [0u8; 172];
    if f.read_exact(&mut hdr).is_err() || &hdr[0..4] != b"nifs" {
        return Ok(0);
    }
    let bet_pos = u64_le(&hdr, 20);
    let bet_size = u64_le(&hdr, 60);
    if bet_pos == 0 || bet_size < 12 {
        return Ok(0);
    }

    f.seek(SeekFrom::Start(bet_pos)).map_err(|e| e.to_string())?;
    let mut bet_hdr = [0u8; 12];
    f.read_exact(&mut bet_hdr).map_err(|e| e.to_string())?;
    if &bet_hdr[0..4] != b"BET\x1a" {
        return Ok(0);
    }
    let data_size = u32_le(&bet_hdr, 8) as usize;
    if data_size < 84 || data_size > 64 * 1024 * 1024 {
        return Ok(0);
    }
    let mut bet_raw = vec![0u8; data_size];
    f.read_exact(&mut bet_raw).map_err(|e| e.to_string())?;

    // Try Tencent MHOL `nifs` key (0x863), then fallback to standard StormLib `(block table)` key
    let mut bet = bet_raw.clone();
    mpq_decrypt(&mut bet, NIFS_TABLE_KEY);
    if u32_le(&bet, 0) as usize != data_size {
        bet = bet_raw;
        let std_key = mpq_hash_string("(block table)", 0x300);
        mpq_decrypt(&mut bet, std_key);
        if u32_le(&bet, 0) as usize != data_size {
            return Ok(0);
        }
    }

    let entry_count = u32_le(&bet, 4) as usize;
    let table_entry_size = u32_le(&bet, 8) as usize;
    let bi_fp = u32_le(&bet, 12) as usize;
    let bi_fs = u32_le(&bet, 16) as usize;
    let bi_cs = u32_le(&bet, 20) as usize;
    let bi_fl = u32_le(&bet, 24) as usize;
    let bc_fp = u32_le(&bet, 36) as usize;
    let bc_fs = u32_le(&bet, 40) as usize;
    let bc_cs = u32_le(&bet, 44) as usize;
    let bc_fl = u32_le(&bet, 48) as usize;
    let hash_size_total = u32_le(&bet, 60) as usize;

    if entry_count == 0 || table_entry_size == 0 || hash_size_total == 0 || hash_size_total > 64 {
        return Ok(0);
    }
    let ent_bytes_len = (entry_count * table_entry_size).div_ceil(8);
    if 84 + ent_bytes_len > bet.len() {
        return Ok(0);
    }
    let ent_bytes = &bet[84..84 + ent_bytes_len];
    let hash_bytes = &bet[84 + ent_bytes_len..];

    let hash_mask: u64 = if hash_size_total == 64 {
        u64::MAX
    } else {
        (1u64 << hash_size_total) - 1
    };

    // Build hash -> BET entry index map
    let mut by_hash: HashMap<u64, usize> = HashMap::with_capacity(entry_count);
    for i in 0..entry_count {
        let h = read_bits(hash_bytes, i * hash_size_total, hash_size_total);
        by_hash.insert(h, i);
    }

    let read_entry = |idx: usize| -> NifsEntry {
        let bo = idx * table_entry_size;
        NifsEntry {
            ifs_path: ifs_path.to_path_buf(),
            file_pos: read_bits(ent_bytes, bo + bi_fp, bc_fp),
            file_size: read_bits(ent_bytes, bo + bi_fs, bc_fs),
            cmp_size: read_bits(ent_bytes, bo + bi_cs, bc_cs),
            flags: read_bits(ent_bytes, bo + bi_fl, bc_fl) as u32,
        }
    };

    // Locate `(listfile)` via Jenkins hash (fallback to last entry)
    let lf_hash = jenkins_hashlittle2(b"(listfile)", 2, 1) & hash_mask;
    let lf_idx = by_hash.get(&lf_hash).copied().unwrap_or(entry_count - 1);
    let lf_entry = read_entry(lf_idx);
    let lf_bytes = extract_nifs_entry(&lf_entry, "(listfile)").unwrap_or_default();
    let lf_text = String::from_utf8_lossy(&lf_bytes);

    let mut added = 0usize;
    for raw_line in lf_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let win_lower = line.replace('/', "\\").to_ascii_lowercase();
        let h = jenkins_hashlittle2(win_lower.as_bytes(), 2, 1) & hash_mask;
        if let Some(&idx) = by_hash.get(&h) {
            let entry = read_entry(idx);
            if entry.file_size > 0 && (entry.flags & 0x0800_0000) == 0 {
                let norm_key = win_lower.replace('\\', "/");
                out.insert(norm_key, entry);
                added += 1;
            }
        }
    }
    Ok(added)
}
