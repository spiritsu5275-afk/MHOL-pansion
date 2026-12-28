#![no_std]
extern crate alloc;

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::stage::{MapId, StageManager};

/// MHOL-pansion global stage ID for Dunes (Night), relocated from legacy m61 -> m91
/// to stay completely clear of GU native (0..27), MH4G (28..37), 3U (50..58/90),
/// MH4U (60..69), MHF-Z Frontier (70..79), and community mods (80..81).
pub const MAP_DUNES_NIGHT: u8 = 91;

const MAP_SILHOUETTE_LOOKUP: u32 = 0x61aabc;

static READY: AtomicBool = AtomicBool::new(false);

extern "C" fn resume_map_silhouette() -> u32 {
    forge::mem::text_addr() + MAP_SILHOUETTE_LOOKUP + 8
}

// Unified quest minimap silhouette remap upstream of Estrellian's 0x61aac8 hook:
// - em151 (Gonngenn Hermitaur) -> 19 (Daimyo Hermitaur silhouette)
// - em149 (Lightenna / Poikilos Lightenna) -> 62 (Seltas Queen silhouette)
#[unsafe(naked)]
unsafe extern "C" fn unified_map_silhouette() {
    core::arch::naked_asm!(
        "push {{r0-r3, ip, lr}}",
        "bl {resume}",
        "str r0, [sp, #16]",
        "pop {{r0-r3, ip, lr}}",
        "mov r0, r5",
        "ldrb r1, [r0, r1]!",
        "cmp r1, #151",
        "moveq r1, #19",
        "cmp r1, #149",
        "moveq r1, #62",
        "bx ip",
        resume = sym resume_map_silhouette,
    );
}

fn install_map_silhouette() {
    let site = forge::mem::text_addr() + MAP_SILHOUETTE_LOOKUP;
    unsafe {
        let code = site as *const u32;
        if code.read() == 0xe51ff004 {
            return;
        }
        if code.read() != 0xe1a00005 || code.add(1).read() != 0xe7f01001 {
            forge::log::prelude::warn!("mhol-core: unexpected quest map layout, skipped silhouette");
            return;
        }
        forge::sys::hook::forge_hook_create(
            site as *const c_void,
            unified_map_silhouette as *const c_void,
            core::ptr::null_mut(),
        );
    }
}

extern "C" fn register_stages() {
    if READY.swap(true, Ordering::AcqRel) {
        return;
    }
    install_map_silhouette();
    if let Some(stages) = StageManager::current() {
        let _ = stages.register(
            MapId(MAP_DUNES_NIGHT),
            12,
            [
                Some(c"旧砂漠【夜】"),
                Some(c"Dunes (Night)"),
                Some(c"Dunes (nuit)"),
                Some(c"Dunas (noche)"),
                Some(c"Dünen (Nacht)"),
                Some(c"Dune (notte)"),
                Some(c"구사막(밤)"),
                Some(c"舊沙漠【夜】"),
                Some(c"旧沙漠【夜】"),
            ],
        );
        forge::log::prelude::info!(
            "mhol-core v2.0.0: registered custom stage m91 (Dunes Night) + minimap silhouettes"
        );
    }
}

#[forge::entry]
fn start() {
    mhgu_sdk::stage::when_ready(register_stages);
}
