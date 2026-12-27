#![no_std]
extern crate alloc;

use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::stage::{MapId, StageManager};

/// MHOL-pansion global stage ID for Dunes (Night), relocated from legacy m61 -> m91
/// to stay completely clear of GU native (0..27), MH4G (28..37), 3U (50..58/90),
/// MH4U (60..69), MHF-Z Frontier (70..79), and community mods (80..81).
pub const MAP_DUNES_NIGHT: u8 = 91;

static READY: AtomicBool = AtomicBool::new(false);

extern "C" fn register_stages() {
    if READY.swap(true, Ordering::AcqRel) {
        return;
    }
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
            "mhol-core v1.5.0: registered custom stage m91 (Dunes Night)"
        );
    }
}

#[forge::entry]
fn start() {
    mhgu_sdk::stage::when_ready(register_stages);
}
