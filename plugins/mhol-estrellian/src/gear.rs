//! GU 1.4 cEquip armor lookup. Level is zero-based in the 44-byte equipment record.
//! Preserve the S series in inventory and promote Lv2+ to its paired R row:
//! - Estrellian:          1313 (Blade S) -> 1315 (Blade R), 1314 (Gunner S) -> 1316 (Gunner R)
//! - Arbiter Estrellian:  1317 (Blade S) -> 1319 (Blade R), 1318 (Gunner S) -> 1320 (Gunner R)
//! - Calamity Estrellian: 1321 (Blade S) -> 1323 (Blade R), 1322 (Gunner S) -> 1324 (Gunner R)
use core::ffi::c_void;

const LOOKUP: u32 = 0x13f054;
const FIRST_EST_S: u32 = 60010;
const FIRST_ARB_S: u32 = 60014;
const FIRST_CAL_S: u32 = 60018;

const ARMOR_NAME_AT: u32 = 0xcf0b8;
const ARMOR_DESC_AT: u32 = 0xcf148;
const PAGE4_DRAW: u32 = 0x57ff24;
const SMITH_PREVIEW: u32 = 0x702888;
const EQUIP_MGR_GLOBAL: u32 = 0x1856b18;
const ICON_MGR_GLOBAL: u32 = 0x1899458;

#[inline]
fn is_estrellian_s_armor(id: u32) -> bool {
    matches!(
        id,
        FIRST_EST_S..=60011 | FIRST_ARB_S..=60015 | FIRST_CAL_S..=60019
    )
}

unsafe fn armor_series_count() -> u32 {
    let base = forge::mem::text_addr();
    let equip_mgr = unsafe { *((base + EQUIP_MGR_GLOBAL) as *const u32) };
    if equip_mgr == 0 {
        return 0;
    }
    let table = unsafe { *((equip_mgr + 60) as *const u32) };
    if table == 0 {
        return 0;
    }
    unsafe { *((table + 100) as *const u32) }
}

unsafe fn lookup_armor_base(category: u32, id: u32) -> u32 {
    if !(1..=5).contains(&category) || id >= unsafe { armor_series_count() } {
        return 0;
    }
    let base = forge::mem::text_addr();
    let equip_mgr = unsafe { *((base + EQUIP_MGR_GLOBAL) as *const u32) };
    if equip_mgr == 0 {
        return 0;
    }
    let slots = unsafe { *((equip_mgr + 4 * (category + 7)) as *const u32) };
    if slots == 0 {
        return 0;
    }
    let obj = slots.wrapping_add(id.wrapping_mul(8));
    let row = unsafe { *((obj + 4) as *const u32) };
    if row != 0 && unsafe { *((row + 4) as *const u32) } == id {
        obj
    } else {
        0
    }
}

/// UI panels look up armor via 0x13c208(category, record.id) and then call
/// rArmorBaseData::get_name_at / get_desc_at with the zero-based level.
/// Promote Lv2 (level == 1) Estrellian S wrappers to their paired R wrapper (+2).
unsafe fn promote_armor_base(armor_base: u32, level: u32) -> u32 {
    if armor_base == 0 || level != 1 {
        return armor_base;
    }
    let row = unsafe { *((armor_base + 4) as *const u32) };
    if row == 0 {
        return armor_base;
    }
    let id = unsafe { *((row + 4) as *const u32) };
    if !is_estrellian_s_armor(id) {
        return armor_base;
    }
    let target = id + 2;
    if target >= unsafe { armor_series_count() } {
        return armor_base;
    }
    let promoted = armor_base.wrapping_add(16);
    let vt = unsafe { *(armor_base as *const u32) };
    let r_vt = unsafe { *(promoted as *const u32) };
    let r_row = unsafe { *((promoted + 4) as *const u32) };
    if r_vt == vt && r_row != 0 && unsafe { *((r_row + 4) as *const u32) } == target {
        promoted
    } else {
        armor_base
    }
}

#[forge::hook(offset = 0xcf0b8)]
unsafe fn armor_name_at(armor_base: u32, level: u32) -> u32 {
    original!(unsafe { promote_armor_base(armor_base, level) }, level)
}

#[forge::hook(offset = 0xcf148)]
unsafe fn armor_desc_at(armor_base: u32, level: u32) -> u32 {
    original!(unsafe { promote_armor_base(armor_base, level) }, level)
}

#[forge::hook(offset = 0x57ff24)]
unsafe fn page4_draw(panel: u32, record: u32) {
    original!(panel, record);
    if panel == 0 || record == 0 {
        return;
    }
    let flags = unsafe { *((record + 4) as *const u16) };
    let category = u32::from(flags & 0x1f);
    let level = u32::from((flags >> 5) & 0x1f);
    let id = u32::from(unsafe { *((record + 6) as *const u16) });
    if !(1..=5).contains(&category) || level != 1 || !is_estrellian_s_armor(id) {
        return;
    }
    let r_base = unsafe { lookup_armor_base(category, id + 2) };
    if r_base == 0 {
        return;
    }
    let vt = unsafe { *(r_base as *const u32) };
    if vt == 0 {
        return;
    }
    let get_rarity: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(*((vt + 0x1c) as *const u32)) };
    let rarity = unsafe { get_rarity(r_base) };
    let set_rarity: unsafe extern "C" fn(u32, u32, u32, u32) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x56e704) };
    unsafe { set_rarity(panel, 0x11, 4, rarity) };
}

#[forge::hook(offset = 0x702888)]
unsafe fn upgrade_preview(smithy: u32) {
    original!(smithy);
    if smithy == 0 {
        return;
    }
    let category = u32::from(unsafe { *((smithy + 0x5c) as *const u16) });
    let id = u32::from(unsafe { *((smithy + 0x5e) as *const u16) });
    let before_lv = unsafe { *((smithy + 0x3082) as *const u8) };
    let after_lv = unsafe { *((smithy + 0x3096) as *const u8) };
    let before_name = unsafe { *((smithy + 0x308c) as *const u32) };
    let after_name = unsafe { *((smithy + 0x30a0) as *const u32) };
    if !(1..=5).contains(&category)
        || !is_estrellian_s_armor(id)
        || before_lv != 0
        || after_lv != 1
        || before_name == 0
        || after_name != before_name
    {
        return;
    }
    let r_base = unsafe { lookup_armor_base(category, id + 2) };
    if r_base == 0 {
        return;
    }
    let vt = unsafe { *(r_base as *const u32) };
    if vt == 0 {
        return;
    }
    let get_name: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(*((vt + 0x3c) as *const u32)) };
    let r_name = unsafe { get_name(r_base) };
    if r_name != 0 {
        unsafe { *((smithy + 0x30a0) as *mut u32) = r_name };
    }
    let base = forge::mem::text_addr();
    let icon_mgr = unsafe { *((base + ICON_MGR_GLOBAL) as *const u32) };
    if icon_mgr != 0 {
        let get_rarity: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(*((vt + 0x1c) as *const u32)) };
        let rarity = unsafe { get_rarity(r_base) };
        let get_color: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x560ef0) };
        let color = unsafe { get_color(icon_mgr, rarity, 1) };
        unsafe { *((smithy + 0x3090) as *mut u32) = color };
    }
}

extern "C" fn resume() -> u32 {
    forge::mem::text_addr() + LOOKUP + 8
}

#[unsafe(naked)]
unsafe extern "C" fn resolve() {
    core::arch::naked_asm!(
        "ldrh r2, [r1, #6]",
        // The preceding native guard has already restricted r3 to 1..=24.
        "cmp r3, #5",
        "bhi 2f",
        // Check Estrellian S (1313, 1314)
        "movw ip, #{first_est}",
        "sub ip, r2, ip",
        "cmp ip, #1",
        "bls 1f",
        // Check Arbiter Estrellian S (1317, 1318)
        "movw ip, #{first_arb}",
        "sub ip, r2, ip",
        "cmp ip, #1",
        "bls 1f",
        "movw ip, #{first_cal}",
        "sub ip, r2, ip",
        "cmp ip, #1",
        "bhi 2f",
        "1:",
        "ldrh ip, [r1, #4]",
        "ubfx ip, ip, #5, #5",
        "cmp ip, #1",
        "bne 2f",
        // Fall back to S if the R catalog is absent.
        "ldr ip, [r0, #60]",
        "cmp ip, #0",
        "beq 2f",
        "ldr ip, [ip, #100]",
        "subs ip, ip, #2",
        "blo 2f",
        "cmp ip, r2",
        "addhi r2, r2, #2",
        "2:",
        "mov r1, r3",
        "push {{r0-r3, ip, lr}}",
        "bl {resume}",
        "str r0, [sp, #16]",
        "pop {{r0-r3, ip, lr}}",
        "bx ip",
        first_est = const FIRST_EST_S,
        first_arb = const FIRST_ARB_S,
        first_cal = const FIRST_CAL_S,
        resume = sym resume,
    )
}

// GU groups upgrades by series. The smithy row selector still receives
// the equipment category (1=head, 2..5=body/arms/waist/legs). Its return
// value is used for the material display, checks and crafting transaction.
// Keep the shared three-material record intact even when switching tabs.
const SMITH_ROW: u32 = 0x70153c;
const TICKET: u16 = 60125;
use core::sync::atomic::{AtomicPtr, Ordering};
type Recipe = [u32; 11];
static HEAD: [AtomicPtr<Recipe>; 2] = [const { AtomicPtr::new(core::ptr::null_mut()) }; 2];

#[forge::hook(offset = 0x70153c)]
unsafe fn upgrade_row(shop: u32, category: u32, index: u32) -> u32 {
    let raw = original!(shop, category, index);
    if raw == 0 || category != 1 {
        return raw;
    }
    let read16 = |offset: u32| unsafe { *((raw + offset) as *const u16) };
    let series = read16(4);
    let Some(cell) = HEAD.get(series.wrapping_sub(FIRST_ARB_S as u16) as usize) else {
        return raw;
    };
    if read16(12) != 2
        || read16(20) != 0
        || unsafe { *((raw + 25) as *const u8) } != 0
        || read16(6) != 0
        || read16(8) != 0
        || read16(10) != 0
        || [read16(14), read16(16), read16(18)] != [60124, 60123, 60122]
    {
        return raw;
    }
    let cached = cell.load(Ordering::Acquire);
    if !cached.is_null() {
        return cached as u32;
    }
    // One immutable, process-lifetime GU row per armor series. It includes
    // the original vtable, and remains valid across later menu selections.
    let mut row = alloc::boxed::Box::new(unsafe { *(raw as *const Recipe) });
    let ptr = row.as_mut_ptr().cast::<u8>();
    unsafe {
        ptr.add(20).cast::<u16>().write(TICKET);
        ptr.add(25).write(1);
    }
    let new = alloc::boxed::Box::into_raw(row);
    match cell.compare_exchange(
        core::ptr::null_mut(),
        new,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => new as u32,
        Err(existing) => {
            unsafe { drop(alloc::boxed::Box::from_raw(new)) };
            existing as u32
        }
    }
}

// GU has five selectors per shell family. Reuse the last valid collision,
// effects and artillery processing for this weapon alone. Extend normal
// shell fixed damage by the last GU step (21 -> 24 -> ... -> 36).
const ARBITER_GL_LEGACY_ID: u32 = 214;
const ARBITER_GL_SDK_ID: u32 = 55118;

fn is_arbiter_gunlance(owner: u32, eq: u32) -> bool {
    let word = |a: u32| unsafe { (a as *const u32).read_unaligned() };
    let header = word(eq + 28);
    if header & 0x1f != 16 {
        return false;
    }
    if (header >> 16) == ARBITER_GL_LEGACY_ID {
        return true;
    }
    let base = forge::mem::text_addr();
    let equip_data = word(base + 0x1856b18);
    if equip_data != 0 {
        let get_base: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x13f03c) };
        let weapon_base = unsafe { get_base(equip_data, eq + 24) };
        if weapon_base != 0 && word(weapon_base + 4) == ARBITER_GL_SDK_ID {
            return true;
        }
    }
    let is_local = unsafe { mhgu_sdk::hunter::local().is_some_and(|h| h == owner) };
    is_local
        && mhgu_sdk::equipment::EquipmentManager::current()
            .and_then(|m| m.weapons().equipped_instance())
            .is_some_and(|inst| inst.equipment.get() == ARBITER_GL_SDK_ID as u16)
}

#[forge::hook(offset = 0x4758c0)]
unsafe fn arbiter_shell(projectile: u32, args: u32) -> u32 {
    let word = |a: u32| unsafe { (a as *const u32).read_unaligned() };
    if args == 0 || word(args + 16) != 8 || word(args + 12) == 0 {
        return original!(projectile, args);
    }
    let owner = word(args + 12);
    let eq = word(owner + 5060);
    if eq == 0 || !is_arbiter_gunlance(owner, eq) {
        return original!(projectile, args);
    }
    let level = (args + 16) as *mut u32;
    unsafe { level.write(4) };
    let ok = original!(projectile, args);
    unsafe { level.write(8) };
    if ok == 1 {
        let fixed = (projectile + 0x13e0) as *mut i16;
        unsafe {
            let value = i32::from(fixed.read());
            if value > 0 {
                fixed.write((value * 3 / 2).min(32767) as i16);
            }
        }
    }
    ok
}

pub fn install() {
    let base = forge::mem::text_addr();
    let shell = (base + 0x4758c0) as *const u32;
    if unsafe { shell.read() == 0xe92d4ff0 && shell.add(1).read() == 0xe28db01c } {
        forge::install_hook!(base, arbiter_shell);
    } else {
        forge::log::prelude::error!("estrellian: unsupported shell initialization");
    }
    let row = (base + SMITH_ROW) as *const u32;
    if unsafe { row.read() == 0xe92d4800 && row.add(1).read() == 0xe2411001 } {
        forge::install_hook!(base, upgrade_row);
    } else {
        forge::log::prelude::error!("estrellian: unsupported smithy lookup");
    }
    let name_at = (base + ARMOR_NAME_AT) as *const u32;
    if unsafe { name_at.read() == 0xe92d48f0 && name_at.add(1).read() == 0xe1a04000 } {
        forge::install_hook!(base, armor_name_at);
    } else {
        forge::log::prelude::error!("estrellian: unsupported armor name lookup");
    }
    let desc_at = (base + ARMOR_DESC_AT) as *const u32;
    if unsafe { desc_at.read() == 0xe92d48f0 && desc_at.add(1).read() == 0xe1a04000 } {
        forge::install_hook!(base, armor_desc_at);
    } else {
        forge::log::prelude::error!("estrellian: unsupported armor description lookup");
    }
    let page4 = (base + PAGE4_DRAW) as *const u32;
    if unsafe { page4.read() == 0xe92d4bf0 && page4.add(1).read() == 0xe1a05001 } {
        forge::install_hook!(base, page4_draw);
    } else {
        forge::log::prelude::error!("estrellian: unsupported armor page4 draw");
    }
    let preview = (base + SMITH_PREVIEW) as *const u32;
    if unsafe { preview.read() == 0xe92d47f0 && preview.add(1).read() == 0xe24dd030 } {
        forge::install_hook!(base, upgrade_preview);
    } else {
        forge::log::prelude::error!("estrellian: unsupported smithy upgrade preview");
    }
    let addr = (forge::mem::text_addr() + LOOKUP) as *const u32;
    unsafe {
        if addr.read() != 0xe1d120b6 || addr.add(1).read() != 0xe1a01003 {
            forge::log::prelude::error!("estrellian: unsupported armor level lookup");
            return;
        }
        forge::sys::hook::forge_hook_create(
            addr as *const c_void,
            resolve as *const c_void,
            core::ptr::null_mut(),
        );
    }
}
