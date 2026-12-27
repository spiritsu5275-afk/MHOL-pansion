//! Conflict-free GU 1.4 Palico (Otomo) Equipment Runtime Extension.
//!
//! Scans `app:/nativeNX/table/equipment/otomo/*.json` and dynamically extends:
//! - `rOtArmorData` (`0x12de0c`, stride 40B) — `sub_13C630` then auto-allocates & binds
//!   `cOtArmor00Base` (Head) and `cOtArmor01Base` (Body) wrappers for all extended IDs!
//! - `rOtWeaponData` (`0x12e2e0`, stride 40B)
//! - `rOtEquipCreate` (`0x4c57f8`, stride 40B — appends to `otArmorCreate.oec` / `otWeaponCreate.oec`)
//! - Palico equipment name/desc virtual getters (`0x0f0864`, `0x0f08fc`, `0x0f0b2c`,
//!   `0x0f0bc8`, `0x0f3b48`, `0x0f3bec`) — zero hook overlap with `0-mhgu-sdk`!
//!
//! Supports full `u16` IDs including `20000+` (`mOtomoEquipBox` & `rOtEquipCreate` both
//! store full 16-bit `u16` IDs, and GU 1.4 static resource key tables already reserve
//! native Palico model IDs `000..=249`, leaving `215..=249` completely free for custom ARCs).

#![no_std]
extern crate alloc;

mod fs;
mod manifest;

use alloc::collections::BTreeMap;
use core::{
    ffi::{CStr, c_char},
    mem,
    sync::atomic::{AtomicBool, Ordering},
};
use manifest::{OtArmorEntry, OtWeaponEntry};
use mhgu_sdk::sync::Shared;

const OTOMO_MANIFEST_DIR: &str = "nativeNX/table/equipment/otomo";

#[derive(Clone, Copy)]
struct TableFns {
    stride: usize,
    alloc: u32,
    free: u32,
    ctor: u32,
}

const OT_ARMOR_FNS: TableFns = TableFns {
    stride: 40,
    alloc: 0x0f10b8,
    free: 0x0f10f4,
    ctor: 0x0f1120,
};

const OT_WEAPON_FNS: TableFns = TableFns {
    stride: 40,
    alloc: 0x0f2950,
    free: 0x0f298c,
    ctor: 0x0f29b8,
};

const OT_CREATE_FNS: TableFns = TableFns {
    stride: 40,
    alloc: 0x4b55dc,
    free: 0x4b5618,
    ctor: 0x4b5644,
};

struct Store {
    armor: BTreeMap<u16, OtArmorEntry>,
    weapons: BTreeMap<u16, OtWeaponEntry>,
    extended: BTreeMap<(u32, u32), bool>,
}

static STORE: Shared<Store> = Shared::new(Store {
    armor: BTreeMap::new(),
    weapons: BTreeMap::new(),
    extended: BTreeMap::new(),
});

static SCANNED: AtomicBool = AtomicBool::new(false);

fn ensure_scanned() {
    if SCANNED.swap(true, Ordering::AcqRel) {
        return;
    }
    let files = fs::scan_json_files(OTOMO_MANIFEST_DIR);
    let mut armor_added = 0usize;
    let mut weapon_added = 0usize;
    STORE.with(|s| {
        for (path, bytes) in files {
            let Some(parsed) = manifest::parse_manifest(&bytes) else {
                forge::log::prelude::warn!("[otomo_gear] Failed to parse manifest {path}");
                continue;
            };
            for a in parsed.armor {
                if s.armor.contains_key(&a.id) {
                    forge::log::prelude::warn!(
                        "[otomo_gear] Duplicate armor id {} in {path}, skipping",
                        a.id
                    );
                    continue;
                }
                s.armor.insert(a.id, a);
                armor_added += 1;
            }
            for w in parsed.weapons {
                if s.weapons.contains_key(&w.id) {
                    forge::log::prelude::warn!(
                        "[otomo_gear] Duplicate weapon id {} in {path}, skipping",
                        w.id
                    );
                    continue;
                }
                s.weapons.insert(w.id, w);
                weapon_added += 1;
            }
        }
    });
    forge::log::prelude::info!(
        "[otomo_gear] Loaded {armor_added} Palico armor sets & {weapon_added} Palico weapons"
    );
}

#[inline]
unsafe fn read_u32(addr: u32) -> u32 {
    unsafe { (addr as *const u32).read_unaligned() }
}

#[inline]
unsafe fn write_at<T: Copy>(base: u32, offset: usize, val: T) {
    unsafe { ((base as usize + offset) as *mut T).write_unaligned(val) };
}

fn current_language() -> usize {
    let base = forge::mem::text_addr();
    let sys = unsafe { read_u32(base + 0x188CA48) };
    if sys == 0 {
        8
    } else {
        unsafe { *((sys + 165) as *const u8) as usize }
    }
}

/// Idempotently extend any GU 1.4 `rData` table (`mCount` at `+100`, `mRows` at `+108`).
unsafe fn extend_table(
    obj: u32,
    fns: TableFns,
    new_count: usize,
    fill: impl FnOnce(u32, usize, usize),
) -> Option<usize> {
    if obj == 0 {
        return None;
    }
    let old_count = unsafe { read_u32(obj + 100) } as usize;
    let old_ptr = unsafe { read_u32(obj + 108) };
    let already = STORE.with(|s| s.extended.contains_key(&(obj, old_ptr)));
    if already {
        return Some(old_count);
    }
    if new_count <= old_count {
        STORE.with(|s| {
            s.extended.insert((obj, old_ptr), true);
        });
        return Some(old_count);
    }
    let byte_len = fns.stride.checked_mul(new_count)?.checked_add(8)?;
    let base = forge::mem::text_addr();
    let alloc: unsafe extern "C" fn(u32, u32) -> u32 = unsafe { mem::transmute(base + fns.alloc) };
    let free: unsafe extern "C" fn(u32) -> u32 = unsafe { mem::transmute(base + fns.free) };
    let ctor: unsafe extern "C" fn(u32) -> u32 = unsafe { mem::transmute(base + fns.ctor) };

    let new_hdr = unsafe { alloc(byte_len as u32, 16) };
    if new_hdr == 0 {
        forge::log::prelude::warn!(
            "[otomo_gear] Allocation failed for table {obj:#x} ({new_count} rows)"
        );
        return None;
    }
    unsafe {
        *(new_hdr as *mut u32) = fns.stride as u32;
        *((new_hdr + 4) as *mut u32) = new_count as u32;
        let new_ptr = new_hdr + 8;
        if old_ptr != 0 && old_count != 0 {
            core::ptr::copy_nonoverlapping(
                old_ptr as *const u8,
                new_ptr as *mut u8,
                old_count * fns.stride,
            );
        }
        for idx in old_count..new_count {
            ctor(new_ptr + (idx * fns.stride) as u32);
        }
        fill(new_ptr, old_count, new_count);
        if old_ptr != 0 {
            free(old_ptr - 8);
        }
        *((obj + 108) as *mut u32) = new_ptr;
        *((obj + 100) as *mut u32) = new_count as u32;
    }
    STORE.with(|s| {
        s.extended.insert((obj, new_hdr + 8), true);
    });
    Some(old_count)
}

unsafe fn write_ot_armor_row(row: u32, a: &OtArmorEntry) {
    unsafe {
        write_at::<u32>(row, 4, u32::from(a.id));
        write_at::<u16>(row, 8, a.sort_id);
        write_at::<u8>(row, 10, a.model_id);
        write_at::<u8>(row, 11, a.rarity);
        write_at::<u32>(row, 12, a.price);
        write_at::<u8>(row, 16, a.enable_head);
        write_at::<u8>(row, 17, a.enable_body);
        write_at::<u16>(row, 18, a.head_def);
        write_at::<[i8; 5]>(row, 20, a.head_res);
        write_at::<u16>(row, 26, a.body_def);
        write_at::<[i8; 5]>(row, 28, a.body_res);
        write_at::<u8>(row, 33, a.icon_color);
        write_at::<u8>(row, 34, a.flag);
        write_at::<u8>(row, 35, a.pigment);
        write_at::<u8>(row, 36, a.head_mask);
        write_at::<u8>(row, 37, a.body_mask);
    }
}

unsafe fn write_ot_weapon_row(row: u32, w: &OtWeaponEntry) {
    unsafe {
        write_at::<u32>(row, 4, u32::from(w.id));
        write_at::<u16>(row, 8, w.model_id);
        write_at::<u8>(row, 10, w.attack_type);
        write_at::<u8>(row, 11, w.sharpness);
        write_at::<u8>(row, 12, w.element);
        write_at::<u8>(row, 13, w.balance_type);
        write_at::<i16>(row, 14, w.melee_atk);
        write_at::<i8>(row, 16, w.melee_aff);
        write_at::<i16>(row, 18, w.melee_elem);
        write_at::<i16>(row, 20, w.range_atk);
        write_at::<i8>(row, 22, w.range_aff);
        write_at::<i16>(row, 24, w.range_elem);
        write_at::<u8>(row, 26, w.icon_color);
        write_at::<u8>(row, 27, w.defense_bonus);
        write_at::<u8>(row, 28, w.rarity);
        write_at::<u16>(row, 30, w.sort_id);
        write_at::<u32>(row, 32, w.price);
        write_at::<u16>(row, 36, w.se_model_id);
    }
}

unsafe fn write_ot_create_row(
    row: u32,
    equip_id: u16,
    rank: u16,
    key_items: [u16; 3],
    items_a: [(u16, u16); 3],
    items_b: [(u16, u16); 3],
) {
    unsafe {
        write_at::<u16>(row, 4, equip_id);
        write_at::<u16>(row, 6, 0);
        write_at::<u16>(row, 8, rank);
        write_at::<[u16; 3]>(row, 10, key_items);
        // Interleaved in-memory layout verified from GU 1.4 0x4b6110:
        // +16..+20 = head/weapon item IDs[0..3], +22..+26 = counts[0..3]
        // +28..+32 = body item IDs[0..3],        +34..+38 = counts[0..3]
        write_at::<[u16; 3]>(row, 16, [items_a[0].0, items_a[1].0, items_a[2].0]);
        write_at::<[u16; 3]>(row, 22, [items_a[0].1, items_a[1].1, items_a[2].1]);
        write_at::<[u16; 3]>(row, 28, [items_b[0].0, items_b[1].0, items_b[2].0]);
        write_at::<[u16; 3]>(row, 34, [items_b[0].1, items_b[1].1, items_b[2].1]);
    }
}

// =========================================================================
// Table Load Hooks (zero overlap with 0-mhgu-sdk)
// =========================================================================

#[forge::hook(offset = 0x12DE0C)]
unsafe fn load_ot_armor_data(this: u32, stream: u32) -> u32 {
    let ok = original!(this, stream);
    if ok == 0 || this == 0 {
        return ok;
    }
    ensure_scanned();
    let max_id = STORE.with(|s| s.armor.keys().next_back().copied());
    let Some(max_id) = max_id else {
        return ok;
    };
    let old_count = unsafe { read_u32(this + 100) } as usize;
    let target = old_count.max(usize::from(max_id) + 1);
    unsafe {
        extend_table(this, OT_ARMOR_FNS, target, |new_ptr, old_c, _new_c| {
            STORE.with(|s| {
                for (&id, entry) in &s.armor {
                    let idx = usize::from(id);
                    if idx >= old_c {
                        write_ot_armor_row(new_ptr + (idx * OT_ARMOR_FNS.stride) as u32, entry);
                    }
                }
            });
        });
    }
    ok
}

#[forge::hook(offset = 0x12E2E0)]
unsafe fn load_ot_weapon_data(this: u32, stream: u32) -> u32 {
    let ok = original!(this, stream);
    if ok == 0 || this == 0 {
        return ok;
    }
    ensure_scanned();
    let max_id = STORE.with(|s| s.weapons.keys().next_back().copied());
    let Some(max_id) = max_id else {
        return ok;
    };
    let old_count = unsafe { read_u32(this + 100) } as usize;
    let target = old_count.max(usize::from(max_id) + 1);
    unsafe {
        extend_table(this, OT_WEAPON_FNS, target, |new_ptr, old_c, _new_c| {
            STORE.with(|s| {
                for (&id, entry) in &s.weapons {
                    let idx = usize::from(id);
                    if idx >= old_c {
                        write_ot_weapon_row(new_ptr + (idx * OT_WEAPON_FNS.stride) as u32, entry);
                    }
                }
            });
        });
    }
    ok
}

#[forge::hook(offset = 0x4C57F8)]
unsafe fn load_ot_equip_create(this: u32, stream: u32) -> u32 {
    let ok = original!(this, stream);
    if ok == 0 || this == 0 {
        return ok;
    }
    ensure_scanned();
    let name = unsafe { CStr::from_ptr((this + 8) as *const c_char) }
        .to_str()
        .unwrap_or("");
    let is_armor = name.contains("otArmorCreate");
    let is_weapon = name.contains("otWeaponCreate");
    if !is_armor && !is_weapon {
        return ok;
    }
    let old_count = unsafe { read_u32(this + 100) } as usize;
    if is_armor {
        let rows: alloc::vec::Vec<(u16, manifest::OtArmorCraft)> = STORE.with(|s| {
            s.armor
                .values()
                .filter_map(|a| Some((a.id, a.craft?)))
                .collect()
        });
        if !rows.is_empty() {
            unsafe {
                extend_table(this, OT_CREATE_FNS, old_count + rows.len(), |ptr, old_c, _| {
                    for (i, (id, c)) in rows.iter().enumerate() {
                        write_ot_create_row(
                            ptr + ((old_c + i) * OT_CREATE_FNS.stride) as u32,
                            *id,
                            c.rank,
                            c.key_items,
                            c.head_items,
                            c.body_items,
                        );
                    }
                });
            }
        }
    } else {
        let rows: alloc::vec::Vec<(u16, manifest::OtWeaponCraft)> = STORE.with(|s| {
            s.weapons
                .values()
                .filter_map(|w| Some((w.id, w.craft?)))
                .collect()
        });
        if !rows.is_empty() {
            unsafe {
                extend_table(this, OT_CREATE_FNS, old_count + rows.len(), |ptr, old_c, _| {
                    for (i, (id, c)) in rows.iter().enumerate() {
                        write_ot_create_row(
                            ptr + ((old_c + i) * OT_CREATE_FNS.stride) as u32,
                            *id,
                            c.rank,
                            c.key_items,
                            c.items,
                            [(0, 0); 3],
                        );
                    }
                });
            }
        }
    }
    ok
}

// =========================================================================
// Localized Text Hooks (Palico-only virtual methods — zero overlap with SDK)
// =========================================================================

fn armor_row_id(wrapper: u32) -> Option<u16> {
    if wrapper == 0 {
        return None;
    }
    let row = unsafe { read_u32(wrapper + 4) };
    if row == 0 {
        return None;
    }
    let id = unsafe { read_u32(row + 4) };
    u16::try_from(id).ok().filter(|&v| v >= 527)
}

fn weapon_row_id(row: u32) -> Option<u16> {
    if row == 0 {
        return None;
    }
    let id = unsafe { read_u32(row + 4) };
    u16::try_from(id).ok().filter(|&v| v >= 509)
}

#[forge::hook(offset = 0x0F0864)]
unsafe fn ot_head_name(this: u32) -> u32 {
    if let Some(id) = armor_row_id(this) {
        let lang = current_language();
        if let Some(ptr) = STORE.with(|s| {
            s.armor
                .get(&id)?
                .head_name
                .pick(lang)
                .map(|c| c.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(this)
}

#[forge::hook(offset = 0x0F08FC)]
unsafe fn ot_head_desc(this: u32) -> u32 {
    if let Some(id) = armor_row_id(this) {
        let lang = current_language();
        if let Some(ptr) = STORE.with(|s| {
            s.armor
                .get(&id)?
                .head_desc
                .pick(lang)
                .map(|c| c.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(this)
}

#[forge::hook(offset = 0x0F0B2C)]
unsafe fn ot_body_name(this: u32) -> u32 {
    if let Some(id) = armor_row_id(this) {
        let lang = current_language();
        if let Some(ptr) = STORE.with(|s| {
            s.armor
                .get(&id)?
                .body_name
                .pick(lang)
                .map(|c| c.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(this)
}

#[forge::hook(offset = 0x0F0BC8)]
unsafe fn ot_body_desc(this: u32) -> u32 {
    if let Some(id) = armor_row_id(this) {
        let lang = current_language();
        if let Some(ptr) = STORE.with(|s| {
            s.armor
                .get(&id)?
                .body_desc
                .pick(lang)
                .map(|c| c.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(this)
}

#[forge::hook(offset = 0x0F3B48)]
unsafe fn ot_weapon_name(this: u32) -> u32 {
    if let Some(id) = weapon_row_id(this) {
        let lang = current_language();
        if let Some(ptr) = STORE.with(|s| {
            s.weapons
                .get(&id)?
                .name
                .pick(lang)
                .map(|c| c.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(this)
}

#[forge::hook(offset = 0x0F3BEC)]
unsafe fn ot_weapon_desc(this: u32) -> u32 {
    if let Some(id) = weapon_row_id(this) {
        let lang = current_language();
        if let Some(ptr) = STORE.with(|s| {
            s.weapons
                .get(&id)?
                .desc
                .pick(lang)
                .map(|c| c.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(this)
}

#[forge::entry]
fn start() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, load_ot_armor_data);
    forge::install_hook!(base, load_ot_weapon_data);
    forge::install_hook!(base, load_ot_equip_create);
    forge::install_hook!(base, ot_head_name);
    forge::install_hook!(base, ot_head_desc);
    forge::install_hook!(base, ot_body_name);
    forge::install_hook!(base, ot_body_desc);
    forge::install_hook!(base, ot_weapon_name);
    forge::install_hook!(base, ot_weapon_desc);
    forge::log::prelude::info!("[otomo_gear] Installed 9 Palico equipment extension hooks");
}
