//! Pure-Rust FSB5 mode=11 (MP3) sample extractor + built-in Windows `msacm32.dll`
//! MPEG Layer-3 -> PCM16 decoder (zero external ffmpeg.exe!) + Switch Nintendo DSP-ADPCM
//! (`WAVE` / multi-group `SBKR` / `SRQR`) sound bank builder.
use crate::pak::ClientIndex;
use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::{
    arc::Asset,
    sound::{encode_switch_adpcm, reserve_dsp_headroom},
};
use serde::Deserialize;
use std::collections::HashMap;
use std::ffi::c_void;

#[derive(Debug, Clone, Deserialize)]
pub struct SoundWaveSpec {
    pub fsb: String,
    pub sample: String,
    pub gain: u8,
}

#[inline]
fn u32_le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
#[inline]
fn u64_le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// Extract all named MP3 streams from an FMOD FSB5 mode=11 bank (stripping 32-byte FMOD frame padding).
pub fn parse_fsb5_mp3_bank(data: &[u8]) -> Result<HashMap<String, (Vec<u8>, u32, u16)>> {
    ensure!(data.len() >= 60 && &data[..4] == b"FSB5", "not an FSB5 bank");
    let n = u32_le(data, 8) as usize;
    let h = u32_le(data, 12) as usize;
    let s = u32_le(data, 16) as usize;
    let size = u32_le(data, 20) as usize;
    let mode = u32_le(data, 24);
    ensure!(mode == 11, "expected FSB5 MP3 mode=11, got mode={mode}");
    ensure!(60 + h + s + size <= data.len(), "truncated FSB5 bank");

    let mut pos = 60usize;
    let mut rows: Vec<(String, usize)> = Vec::with_capacity(n);
    for i in 0..n {
        let entry = u64_le(data, pos);
        pos += 8;
        let mut more = (entry & 1) != 0;
        while more {
            let extra = u32_le(data, pos);
            pos += 4 + (((extra >> 1) & 0x00FF_FFFF) as usize);
            more = (extra & 1) != 0;
        }
        let name_off = 60 + h + u32_le(data, 60 + h + 4 * i) as usize;
        let nul = data[name_off..]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(0);
        let nm = String::from_utf8_lossy(&data[name_off..name_off + nul])
            .to_ascii_lowercase();
        let data_off = (((entry >> 7) & 0x07FF_FFFF) as usize) * 32;
        rows.push((nm, data_off));
    }

    let data_base = 60 + h + s;
    let mut out = HashMap::with_capacity(n);
    const BITRATES: [usize; 16] = [
        0, 32000, 40000, 48000, 56000, 64000, 80000, 96000,
        112000, 128000, 160000, 192000, 224000, 256000, 320000, 0,
    ];
    const RATES: [u32; 4] = [44100, 48000, 32000, 44100];

    for idx in 0..rows.len() {
        let (ref name, a) = rows[idx];
        let b = if idx + 1 < rows.len() {
            rows[idx + 1].1
        } else {
            size
        };
        if b <= a || data_base + b > data.len() {
            continue;
        }
        let stream = &data[data_base + a..data_base + b];
        let mut end = 0usize;
        let mut frames = Vec::with_capacity(stream.len());
        let mut sample_rate = 44100u32;
        let mut channels = 2u16;
        while end + 4 <= stream.len() && stream[end] == 0xFF && (stream[end + 1] & 0xE0) == 0xE0 {
            let b2 = stream[end + 2];
            let b3 = stream[end + 3];
            let br_idx = (b2 >> 4) as usize;
            let sr_idx = ((b2 >> 2) & 3) as usize;
            let pad = ((b2 >> 1) & 1) as usize;
            let br = BITRATES[br_idx];
            let sr = RATES[sr_idx];
            if br == 0 || sr == 0 {
                break;
            }
            sample_rate = sr;
            channels = if ((b3 >> 6) & 3) == 3 { 1 } else { 2 };
            let flen = 144 * br / (sr as usize) + pad;
            if end + flen > stream.len() {
                break;
            }
            frames.extend_from_slice(&stream[end..end + flen]);
            // FMOD aligns individual MP3 frames inside FSB5 to 4-byte boundaries
            end += (flen + 3) & !3;
        }
        if !frames.is_empty() {
            out.insert(name.clone(), (frames, sample_rate, channels));
        }
    }
    Ok(out)
}

// ---- Built-in Windows `msacm32.dll` (l3codeca.acm) MP3 -> PCM16 Decoder ----

#[cfg(windows)]
mod win_acm {
    use super::*;

    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    struct MpegLayer3WaveFormat {
        wfx: WaveFormatEx,
        w_id: u16,
        fdw_flags: u32,
        n_block_size: u16,
        n_frames_per_block: u16,
        n_codec_delay: u16,
    }

    #[repr(C)]
    struct AcmStreamHeader {
        cb_struct: u32,
        fdw_status: u32,
        dw_user: usize,
        pb_src: *mut u8,
        cb_src_length: u32,
        cb_src_length_used: u32,
        dw_src_user: usize,
        pb_dst: *mut u8,
        cb_dst_length: u32,
        cb_dst_length_used: u32,
        dw_dst_user: usize,
        dw_reserved_driver: [u32; 15],
    }

    #[link(name = "msacm32")]
    unsafe extern "system" {
        fn acmStreamOpen(
            phas: *mut *mut c_void,
            had: *mut c_void,
            pwfx_src: *const c_void,
            pwfx_dst: *const c_void,
            pwfltr: *const c_void,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn acmStreamSize(
            has: *mut c_void,
            cb_input: u32,
            pdw_output_bytes: *mut u32,
            fdw_size: u32,
        ) -> u32;
        fn acmStreamPrepareHeader(
            has: *mut c_void,
            pash: *mut AcmStreamHeader,
            fdw_prepare: u32,
        ) -> u32;
        fn acmStreamConvert(
            has: *mut c_void,
            pash: *mut AcmStreamHeader,
            fdw_convert: u32,
        ) -> u32;
        fn acmStreamUnprepareHeader(
            has: *mut c_void,
            pash: *mut AcmStreamHeader,
            fdw_unprepare: u32,
        ) -> u32;
        fn acmStreamClose(has: *mut c_void, fdw_close: u32) -> u32;
    }

    pub fn decode_mp3_to_mono_32k(mp3: &[u8], sample_rate: u32, channels: u16) -> Result<Vec<i16>> {
        ensure!(mp3.len() >= 4, "empty mp3 stream");
        let b2 = mp3[2];
        const BITRATES: [u32; 16] = [
            0, 32000, 40000, 48000, 56000, 64000, 80000, 96000,
            112000, 128000, 160000, 192000, 224000, 256000, 320000, 0,
        ];
        let br = BITRATES[(b2 >> 4) as usize].max(128000);
        let block_size = (144 * br / sample_rate) as u16;

        let src_fmt = MpegLayer3WaveFormat {
            wfx: WaveFormatEx {
                w_format_tag: 0x0055, // WAVE_FORMAT_MPEGLAYER3
                n_channels: channels,
                n_samples_per_sec: sample_rate,
                n_avg_bytes_per_sec: br / 8,
                n_block_align: 1,
                w_bits_per_sample: 0,
                cb_size: 12,
            },
            w_id: 1, // MPEGLAYER3_ID_MPEG
            fdw_flags: 2, // MPEGLAYER3_FLAG_PADDING_OFF
            n_block_size: block_size,
            n_frames_per_block: 1,
            n_codec_delay: 0,
        };
        let dst_fmt = WaveFormatEx {
            w_format_tag: 1, // WAVE_FORMAT_PCM
            n_channels: channels,
            n_samples_per_sec: sample_rate,
            n_avg_bytes_per_sec: sample_rate * (channels as u32) * 2,
            n_block_align: channels * 2,
            w_bits_per_sample: 16,
            cb_size: 0,
        };

        let mut has: *mut c_void = std::ptr::null_mut();
        let rc = unsafe {
            acmStreamOpen(
                &mut has,
                std::ptr::null_mut(),
                &src_fmt as *const _ as *const c_void,
                &dst_fmt as *const _ as *const c_void,
                std::ptr::null(),
                0,
                0,
                0,
            )
        };
        if rc != 0 || has.is_null() {
            bail!("acmStreamOpen failed with code 0x{rc:08X}");
        }

        let mut dst_len = 0u32;
        let rc_sz = unsafe { acmStreamSize(has, mp3.len() as u32, &mut dst_len, 0) };
        let out_cap = if rc_sz == 0 && dst_len > 0 {
            (dst_len as usize).max(mp3.len() * 12)
        } else {
            mp3.len() * 14
        };
        let mut src_buf = mp3.to_vec();
        let mut dst_buf = vec![0u8; out_cap];
        let mut hdr = AcmStreamHeader {
            cb_struct: std::mem::size_of::<AcmStreamHeader>() as u32,
            fdw_status: 0,
            dw_user: 0,
            pb_src: src_buf.as_mut_ptr(),
            cb_src_length: src_buf.len() as u32,
            cb_src_length_used: 0,
            dw_src_user: 0,
            pb_dst: dst_buf.as_mut_ptr(),
            cb_dst_length: dst_buf.len() as u32,
            cb_dst_length_used: 0,
            dw_dst_user: 0,
            dw_reserved_driver: [0; 15],
        };

        let prep_rc = unsafe { acmStreamPrepareHeader(has, &mut hdr, 0) };
        if prep_rc != 0 {
            unsafe { acmStreamClose(has, 0) };
            bail!("acmStreamPrepareHeader failed with 0x{prep_rc:08X}");
        }
        // ACM_STREAMCONVERTF_START (0x10) | ACM_STREAMCONVERTF_END (0x20)
        let conv_rc = unsafe { acmStreamConvert(has, &mut hdr, 0x10 | 0x20) };
        let used = hdr.cb_dst_length_used as usize;
        unsafe {
            acmStreamUnprepareHeader(has, &mut hdr, 0);
            acmStreamClose(has, 0);
        }
        if conv_rc != 0 || used < 4 {
            bail!("acmStreamConvert failed with 0x{conv_rc:08X}, used={used}");
        }

        // Mix to mono i16
        let raw_samples: Vec<i16> = if channels == 2 {
            dst_buf[..used]
                .chunks_exact(4)
                .map(|c| {
                    let l = i16::from_le_bytes([c[0], c[1]]) as i32;
                    let r = i16::from_le_bytes([c[2], c[3]]) as i32;
                    ((l + r) / 2) as i16
                })
                .collect()
        } else {
            dst_buf[..used]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect()
        };

        Ok(resample_mono(&raw_samples, sample_rate, 32000))
    }
}

fn resample_mono(src: &[i16], src_rate: u32, dst_rate: u32) -> Vec<i16> {
    if src.is_empty() || src_rate == dst_rate {
        return src.to_vec();
    }
    let dst_len = ((src.len() as u64 * dst_rate as u64) / src_rate as u64).max(1) as usize;
    let ratio = src_rate as f64 / dst_rate as f64;
    let mut out = Vec::with_capacity(dst_len);
    for i in 0..dst_len {
        let pos = i as f64 * ratio;
        let i0 = (pos.floor() as usize).min(src.len() - 1);
        let i1 = (i0 + 1).min(src.len() - 1);
        let frac = pos - i0 as f64;
        let v = src[i0] as f64 * (1.0 - frac) + src[i1] as f64 * frac;
        out.push(v.round().clamp(-32768.0, 32767.0) as i16);
    }
    out
}

fn decode_mp3_pcm32k(mp3: &[u8], sample_rate: u32, channels: u16) -> Vec<i16> {
    #[cfg(windows)]
    {
        if let Ok(pcm) = win_acm::decode_mp3_to_mono_32k(mp3, sample_rate, channels) {
            if pcm.len() >= 1024 {
                return pcm;
            }
        }
    }
    // Safe fallback: 0.25s silence so Switch rSoundBank never crashes even if codec unavailable
    vec![0i16; 8000]
}

/// Build complete Switch `WAVE` + `SBKR` + `SRQR` assets for a monster sound bank
/// directly from retail MHOL `.fsb` files inside `ClientIndex`.
/// Automatically splits SBKR into groups of `<= 32` waves (prevents GU rSoundBank overflow on 86-wave crab!).
pub fn build_monster_sound_bank(
    idx: &ClientIndex,
    sound_path: &str,
    waves: &[SoundWaveSpec],
    fsb_cache: &mut HashMap<String, HashMap<String, (Vec<u8>, u32, u16)>>,
    is_crab_style: bool,
) -> Result<Vec<Asset>> {
    let count = waves.len();
    ensure!(count > 0 && count < 128, "invalid wave count {count}");
    let grp_size = 32usize;
    let num_groups = count.div_ceil(grp_size);

    let mut sb = Vec::new();
    sb.extend_from_slice(b"SBKR");
    sb.extend_from_slice(&4u32.to_le_bytes());
    sb.extend_from_slice(&(num_groups as u32).to_le_bytes());
    sb.extend_from_slice(&(count as u32).to_le_bytes());
    sb.extend_from_slice(&0u32.to_le_bytes());
    for g in 0..num_groups {
        let first = g * grp_size;
        let size = grp_size.min(count - first);
        sb.extend_from_slice(&((g + 1) as u16).to_le_bytes());
        sb.push((size * 2) as u8);
        sb.push(8u8);
        sb.extend_from_slice(&(first as u32).to_le_bytes());
        sb.extend_from_slice(&0u32.to_le_bytes());
    }

    let mut sr = vec![0u8; 52];
    sr[0..4].copy_from_slice(b"SRQR");
    sr[4..8].copy_from_slice(&5u32.to_le_bytes());
    sr[8..12].copy_from_slice(&(count as u32).to_le_bytes());
    sr[28..32].copy_from_slice(&0x0291_DF77u32.to_le_bytes());

    let mut assets = Vec::with_capacity(count + 2);
    for (i, wspec) in waves.iter().enumerate() {
        let fsb_key = wspec.fsb.to_ascii_lowercase();
        if !fsb_cache.contains_key(&fsb_key) {
            let raw = idx
                .read_bytes(&fsb_key)
                .map_err(|e| anyhow::anyhow!("read FSB {fsb_key}: {e}"))?;
            let parsed = parse_fsb5_mp3_bank(&raw)
                .with_context(|| format!("parse FSB5 {fsb_key}"))?;
            fsb_cache.insert(fsb_key.clone(), parsed);
        }
        let mut pcm = if let Some((mp3, sr_hz, ch)) = fsb_cache[&fsb_key].get(&wspec.sample) {
            decode_mp3_pcm32k(mp3, *sr_hz, *ch)
        } else {
            vec![0i16; 8000]
        };
        reserve_dsp_headroom(&mut pcm);
        let wave_name = format!(r"{sound_path}\w{i:02}");
        assets.push(Asset {
            name: wave_name.clone(),
            kind: 0x79C4_7B59,
            data: encode_switch_adpcm(&pcm, 32000),
        });

        let grp_id = (i / grp_size + 1) as u16;
        let local_id = (i % grp_size + 1) as u8;

        // SBKR entry (name + NUL + 80B row)
        sb.extend_from_slice(wave_name.as_bytes());
        sb.push(0);
        let mut srow = [0u8; 80];
        srow[0..4].copy_from_slice(&0x79C4_7B59u32.to_le_bytes());
        srow[5] = 87;
        srow[9] = wspec.gain;
        srow[10..12].copy_from_slice(&[0x7F, 0x7F]);
        srow[13..15].copy_from_slice(&[0xC1, 0x3F]);
        srow[25] = 127;
        srow[27] = 127;
        srow[52] = 127;
        srow[28..32].copy_from_slice(&(1.0f32 / 3.0).to_le_bytes());
        srow[32..36].copy_from_slice(&(2.0f32 / 3.0).to_le_bytes());
        let atten_near: u16 = if is_crab_style { 500 } else { 350 };
        let atten_far: u16 = if is_crab_style { 3500 } else { 2000 };
        srow[42..44].copy_from_slice(&atten_near.to_le_bytes());
        srow[64..66].copy_from_slice(&[0xFF, 0xFF]);
        srow[67] = 24;
        srow[70..72].copy_from_slice(&atten_far.to_le_bytes());
        srow[75..78].copy_from_slice(&[local_id, local_id, local_id]);
        sb.extend_from_slice(&srow);

        // SRQR entry (132B row)
        let mut rrow = [0u8; 132];
        rrow[0..2].copy_from_slice(&(4096u16 + i as u16).to_le_bytes());
        rrow[2] = local_id;
        rrow[3] = 127;
        rrow[8] = 1;
        rrow[18] = 1;
        rrow[21] = 1;
        rrow[24] = if is_crab_style { 4 } else { 1 };
        rrow[16] = 100;
        rrow[20] = 100;
        rrow[104] = 100;
        rrow[28..30].copy_from_slice(&u16::MAX.to_le_bytes());
        rrow[30..32].copy_from_slice(&grp_id.to_le_bytes());
        rrow[32..34].copy_from_slice(&u16::MAX.to_le_bytes());
        let pan = if is_crab_style { 0.0f32 } else { -2.1f32 };
        rrow[36..40].copy_from_slice(&pan.to_le_bytes());
        rrow[40..44].copy_from_slice(&pan.to_le_bytes());
        rrow[56] = 47;
        rrow[60] = 47;
        rrow[96..100].copy_from_slice(&(-96.0f32).to_le_bytes());
        rrow[100..104].copy_from_slice(&u32::MAX.to_le_bytes());
        rrow[124..128].copy_from_slice(&u32::MAX.to_le_bytes());
        sr.extend_from_slice(&rrow);
    }

    let name_tbl_off = sr.len() as u32;
    sr[32..36].copy_from_slice(&name_tbl_off.to_le_bytes());
    sr.extend_from_slice(&(name_tbl_off + 4).to_le_bytes());
    sr.extend_from_slice(sound_path.as_bytes());
    sr.push(0);
    while sr.len() % 4 != 0 {
        sr.push(0);
    }
    let end_len = sr.len() as u32;
    for k in 0..4 {
        sr[36 + k * 4..40 + k * 4].copy_from_slice(&end_len.to_le_bytes());
    }

    assets.push(Asset {
        name: sound_path.to_string(),
        kind: 0x15D7_82FB,
        data: sb,
    });
    assets.push(Asset {
        name: sound_path.to_string(),
        kind: 0x1BCC_4966,
        data: sr,
    });
    Ok(assets)
}
