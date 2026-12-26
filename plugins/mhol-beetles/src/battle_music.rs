//! Use the resident SDK's private STQR slot. The SDK owns the selector hook,
//! reference counts and the handoff to GU for unrelated encounters.
use core::ffi::c_char;
use core::sync::atomic::{AtomicBool, Ordering};

// The SDK headers used by the builder predate BattleBgmV1. Match the
// published BBG1 ABI provided by the installed mhgu-sdk.nro.
#[repr(C)]
struct BattleBgmV1 {
    register: extern "C" fn(u16, *const c_char, extern "C" fn(u16) -> u32) -> bool,
}
const BANK: &core::ffi::CStr = cr"sound\bgm\battle\bgm_em149";
static FIRST_SELECT: AtomicBool = AtomicBool::new(true);

extern "C" fn select(_: u16) -> u32 {
    if FIRST_SELECT.swap(false, Ordering::Relaxed) {
        forge::log::prelude::info!("em149: private BGM requested, cue 115");
    }
    115
}

pub fn install() {
    let Some(api) = (unsafe {
        mhgu_sdk::service::find_on_game_thread::<BattleBgmV1>(
            c"mhgu::BattleBgmV1", u32::from_le_bytes(*b"BBG1"),
        )
    }) else {
        forge::log::prelude::error!("em149: BattleBgmV1 unavailable");
        return;
    };
    for kind in [crate::port::SPECIES, crate::port::CAL_SPECIES] {
        if !(api.register)(kind.get(), BANK.as_ptr(), select) {
            forge::log::prelude::error!("em149: BGM registration failed for {}", kind.get());
        }
    }
}
