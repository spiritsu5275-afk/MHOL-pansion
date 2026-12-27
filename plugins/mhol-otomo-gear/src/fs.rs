//! GU 1.4 `nn::fs` read-only helpers for scanning `app:/nativeNX/table/equipment/otomo/`.

use alloc::{format, string::String, vec, vec::Vec};
use core::ffi::{CStr, c_char};

const PATH_NOT_FOUND: u32 = 0x202;
const RESULT_MASK: u32 = 0x3fffff;
const MAX_DIR_ENTRIES: usize = 512;

macro_rules! nn_fs {
    ($offset:expr, $sig:ty) => {
        core::mem::transmute::<usize, $sig>(forge::mem::text_addr() as usize + $offset)
    };
}

pub fn romfs_mount() -> &'static str {
    let m = forge::fs::romfs::mount_point();
    if m.is_empty() { "app" } else { m }
}

struct FileHandle(u32);

impl FileHandle {
    fn open_read(path: &CStr) -> Option<Self> {
        let mut h = 0u32;
        let rc = unsafe {
            nn_fs!(0x13f04b4, extern "C" fn(&mut u32, *const c_char, i32) -> u32)(
                &mut h,
                path.as_ptr(),
                1,
            )
        };
        if rc == 0 {
            Some(Self(h))
        } else {
            None
        }
    }
}

impl Drop for FileHandle {
    fn drop(&mut self) {
        unsafe { nn_fs!(0x13f046c, extern "C" fn(u32))(self.0) };
    }
}

pub fn read_file(path: &CStr, limit: usize) -> Option<Vec<u8>> {
    let f = FileHandle::open_read(path)?;
    let mut sz = 0i64;
    let rc = unsafe { nn_fs!(0x13f043c, extern "C" fn(&mut i64, u32) -> u32)(&mut sz, f.0) };
    if rc != 0 || sz <= 0 || (sz as usize) > limit {
        return None;
    }
    let mut buf = vec![0u8; sz as usize];
    let mut read_n = 0usize;
    let rc = unsafe {
        nn_fs!(
            0x13f0448,
            extern "C" fn(&mut usize, u32, i64, *mut u8, usize) -> u32
        )(&mut read_n, f.0, 0, buf.as_mut_ptr(), buf.len())
    };
    if rc != 0 || read_n != buf.len() {
        return None;
    }
    Some(buf)
}

#[derive(Clone)]
#[repr(C, align(8))]
struct RawDirEntry {
    name: [u8; 769],
    _pad0: [u8; 3],
    entry_type: u8,
    _pad1: [u8; 3],
    file_size: i64,
}

const _: () = assert!(core::mem::size_of::<RawDirEntry>() == 784);

impl Default for RawDirEntry {
    fn default() -> Self {
        Self {
            name: [0; 769],
            _pad0: [0; 3],
            entry_type: 0,
            _pad1: [0; 3],
            file_size: 0,
        }
    }
}

struct DirHandle(u32);

impl DirHandle {
    fn open(path: &CStr) -> Option<Self> {
        let mut h = 0u32;
        let rc = unsafe {
            nn_fs!(0x13f0478, extern "C" fn(&mut u32, *const c_char, i32) -> u32)(
                &mut h,
                path.as_ptr(),
                3,
            )
        };
        if rc == 0 {
            Some(Self(h))
        } else if rc & RESULT_MASK == PATH_NOT_FOUND {
            None
        } else {
            None
        }
    }
}

impl Drop for DirHandle {
    fn drop(&mut self) {
        unsafe { nn_fs!(0x13f03e8, extern "C" fn(u32))(self.0) };
    }
}

pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
}

pub fn list_dir(path: &CStr) -> Option<Vec<DirEntry>> {
    let dir = DirHandle::open(path)?;
    let mut count = 0i64;
    let rc = unsafe { nn_fs!(0x13f0484, extern "C" fn(&mut i64, u32) -> u32)(&mut count, dir.0) };
    if rc != 0 || count <= 0 {
        return Some(Vec::new());
    }
    let count = (count as usize).min(MAX_DIR_ENTRIES);
    let mut raw = vec![RawDirEntry::default(); count];
    let mut read_n = 0i64;
    let rc = unsafe {
        nn_fs!(
            0x13f0490,
            extern "C" fn(&mut i64, *mut RawDirEntry, u32, i64) -> u32
        )(&mut read_n, raw.as_mut_ptr(), dir.0, count as i64)
    };
    if rc != 0 {
        return None;
    }
    let valid = usize::try_from(read_n.max(0)).unwrap_or(0).min(raw.len());
    let mut out = Vec::with_capacity(valid);
    for e in &raw[..valid] {
        let len = e.name.iter().position(|&b| b == 0).unwrap_or(e.name.len());
        let Ok(name) = core::str::from_utf8(&e.name[..len]) else {
            continue;
        };
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        out.push(DirEntry {
            name: String::from(name),
            is_dir: e.entry_type == 0,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Some(out)
}

pub fn scan_json_files(dir_rel: &str) -> Vec<(String, Vec<u8>)> {
    let mount = romfs_mount();
    let mut out = Vec::new();
    scan_rec(mount, dir_rel, 0, &mut out);
    out
}

fn scan_rec(mount: &str, rel: &str, depth: usize, out: &mut Vec<(String, Vec<u8>)>) {
    if depth > 2 {
        return;
    }
    let full = format!("{mount}:/{rel}\0");
    let Ok(cpath) = CStr::from_bytes_with_nul(full.as_bytes()) else {
        return;
    };
    let Some(entries) = list_dir(cpath) else {
        return;
    };
    for e in entries {
        let child_rel = format!("{rel}/{}", e.name);
        if e.is_dir {
            scan_rec(mount, &child_rel, depth + 1, out);
        } else if e.name.len() > 5
            && e.name.as_bytes()[e.name.len() - 5..].eq_ignore_ascii_case(b".json")
            && !e.name.starts_with('.')
        {
            let fpath = format!("{mount}:/{child_rel}\0");
            if let Ok(cf) = CStr::from_bytes_with_nul(fpath.as_bytes())
                && let Some(bytes) = read_file(cf, 2 * 1024 * 1024)
            {
                out.push((child_rel, bytes));
            }
        }
    }
}
