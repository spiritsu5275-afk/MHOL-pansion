//! GU 1.4 quest map silhouette lookup. The target portrait uses separate assets.
use core::ffi::c_void;

const LOOKUP: u32 = 0x61aabc;

extern "C" fn resume_map() -> u32 {
    forge::mem::text_addr() + LOOKUP + 8
}

// Intercept the byte load upstream of the Estrellian lookup at 61aac8.
// Keep the writeback to r0. GU handles paint, elevation and death.
#[unsafe(naked)]
unsafe extern "C" fn silhouette() {
    core::arch::naked_asm!(
        "push {{r0-r3, ip, lr}}",
        "bl {resume}",
        "str r0, [sp, #16]",
        "pop {{r0-r3, ip, lr}}",
        "mov r0, r5",
        "ldrb r1, [r0, r1]!",
        "cmp r1, #151",
        "moveq r1, #19",
        "bx ip",
        resume = sym resume_map,
    );
}

pub fn install() {
    let site = forge::mem::text_addr() + LOOKUP;
    unsafe {
        let code = site as *const u32;
        if code.read() == 0xe51ff004 {
            // Already hooked by a sibling em151 plugin (e.g. standalone Aoi Hermitaur).
            return;
        }
        if code.read() != 0xe1a00005 || code.add(1).read() != 0xe7f01001 {
            forge::log::prelude::error!("em151: unexpected quest map layout, skipped silhouette");
            return;
        }
        forge::sys::hook::forge_hook_create(
            site as *const c_void,
            silhouette as *const c_void,
            core::ptr::null_mut(),
        );
    }
}
