//! GU 1.4 quest map silhouette lookup & Butterfly (`em113_01` + `em113_03`) small-unit UI exclusion:
//! - Maps Estrellian (`em113_00`) & Arbiter Estrellian (`em113_02`) minimap silhouettes to Gore Magala (71).
//! - Excludes BOTH Starlight Butterfly (`em113_01`) and Arbiter Butterfly (`em113_03`) from Target Camera
//!   lock-on (`0x029870`, `0x0204d0`) and Quest Minimap boss icons (`0x61a86c`).
use core::ffi::c_void;

const LOOKUP: u32 = 0x61aac8;
const TARGET_CAM_FILTER: u32 = 0x0204d0;
const SENEMY_PTR_OFFSET: u32 = 0x1851fe0;

extern "C" fn resume_map() -> u32 {
    forge::mem::text_addr() + LOOKUP + 8
}

extern "C" fn resume_tcam() -> u32 {
    forge::mem::text_addr() + TARGET_CAM_FILTER + 8
}

#[inline]
fn is_hidden_butterfly(species: u16) -> bool {
    species == crate::port::BUTTERFLY_SPECIES.get() || species == crate::port::CAL_FLY_SPECIES.get()
        || species == crate::port_u02::BUTTERFLY_SPECIES.get()
}

#[unsafe(naked)]
unsafe extern "C" fn silhouette() {
    core::arch::naked_asm!(
        "push {{r0-r3, ip, lr}}",
        "bl {resume}",
        "str r0, [sp, #16]",
        "pop {{r0-r3, ip, lr}}",
        "cmp r1, #{species}",
        "moveq r1, #71",
        "ldr r6, [r2, r1, lsl #2]",
        "sub r1, r6, #7",
        "bx ip",
        species = const crate::port::SPECIES.base_id(),
        resume = sym resume_map,
    );
}

// Treat BOTH `em113_01` (星羽蝶) and `em113_03` (灭星羽蝶) as non-lockable small units in Target Camera!
#[unsafe(naked)]
unsafe extern "C" fn filter_target_cam() {
    core::arch::naked_asm!(
        "push {{r1-r3, ip, lr}}",
        "bl {resume}",
        "str r0, [sp, #12]",
        "pop {{r1-r3, ip, lr}}",
        "ldrb r0, [r5, fp]",
        "cmp r0, #0",
        "bne 2f",
        "push {{r1, r2}}",
        "movw r1, #0xb5f0",
        "ldrh r1, [r5, r1]",
        "movw r2, #{fly_id_1}",
        "cmp r1, r2",
        "moveq r0, #1",
        "movw r2, #{fly_id_3}",
        "cmp r1, r2",
        "moveq r0, #1",
        "movw r2, #{fly_id_5}",
        "cmp r1, r2",
        "moveq r0, #1",
        "pop {{r1, r2}}",
        "2:",
        "cmp r0, #0",
        "bx ip",
        fly_id_5 = const crate::port::CAL_FLY_SPECIES.get(),
        fly_id_1 = const crate::port::BUTTERFLY_SPECIES.get(),
        fly_id_3 = const crate::port_u02::BUTTERFLY_SPECIES.get(),
        resume = sym resume_tcam,
    );
}

#[forge::hook(offset = 0x29870)]
unsafe fn count_targetable_bosses() -> u32 {
    let base = forge::mem::text_addr();
    let roster = unsafe { *((base + SENEMY_PTR_OFFSET) as *const u32) };
    if roster == 0 {
        return 0;
    }
    let mut count = 0u32;
    for slot in 0..10u32 {
        let actor = unsafe { *((roster + 28 + slot * 4) as *const u32) };
        if actor == 0 {
            continue;
        }
        let is_small = unsafe { *((actor + 0xb5f7) as *const u8) };
        if is_small != 0 {
            continue;
        }
        let species = unsafe { *((actor + 0xb5f0) as *const u16) };
        if is_hidden_butterfly(species) {
            continue;
        }
        count += 1;
    }
    count
}

#[forge::hook(offset = 0x61a86c)]
unsafe fn minimap_show_enemy(this: u32, actor: u32, out_mode: u32, flag: u32) -> u32 {
    if actor != 0 {
        let species = unsafe { *((actor + 0xb5f0) as *const u16) };
        if is_hidden_butterfly(species) {
            return 1;
        }
    }
    original!(this, actor, out_mode, flag)
}

pub fn install() {
    let base = forge::mem::text_addr();
    let site = base + LOOKUP;
    unsafe {
        let code = site as *const u32;
        if code.read() != 0xe7926101 || code.add(1).read() != 0xe2461007 {
            forge::log::prelude::error!(
                "estrellian: unexpected quest map layout, skipped silhouette"
            );
        } else {
            forge::sys::hook::forge_hook_create(
                site as *const c_void,
                silhouette as *const c_void,
                core::ptr::null_mut(),
            );
        }

        let tcam_site = base + TARGET_CAM_FILTER;
        let tcam_code = tcam_site as *const u32;
        if tcam_code.read() != 0xe7d5000b || tcam_code.add(1).read() != 0xe3500000 {
            forge::log::prelude::error!(
                "estrellian: unexpected TargetCamera layout, skipped butterfly filter"
            );
        } else {
            forge::sys::hook::forge_hook_create(
                tcam_site as *const c_void,
                filter_target_cam as *const c_void,
                core::ptr::null_mut(),
            );
        }

        let count_code = (base + 0x29870) as *const u32;
        if count_code.read() == 0xe92d4010 {
            forge::install_hook!(base, count_targetable_bosses);
        }

        let mini_code = (base + 0x61a86c) as *const u32;
        if mini_code.read() == 0xe92d41f0 {
            forge::install_hook!(base, minimap_show_enemy);
        }
    }
}
