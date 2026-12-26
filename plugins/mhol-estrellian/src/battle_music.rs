//! GU 1.4 battle music selection via composable Forge hook (0x4e60d4).
//! Chains cleanly with other monster BGM plugins (e.g. 10-MHGU-SevenMonsters).
//! - `em113_00` (Estrellian, 0x0071)         -> Bank 1, Cue 113 (`bgm_em113_Estrellian.opus`)
//! - `em113_02` (Arbiter Estrellian, 0x0271) -> Bank 1, Cue 114 (`bgm_em113_u02_ArbiterEstrellian.opus`)
use core::sync::atomic::{AtomicBool, Ordering};

static INSTALLED: AtomicBool = AtomicBool::new(false);

// r0 = manager/ctx, r1 = encounter record (u16 full species ID `(var << 8) | base_id` at +0),
// r2 = *mut u8 bank byte (1 = bgm_bt.stqr), r3 = *mut u32 cue ID.
#[forge::hook(offset = 0x4e60d4)]
unsafe fn select_battle_bgm(a0: u32, record: *const u16, bank: *mut u8, cue: *mut u32) -> u32 {
    if !record.is_null() && !bank.is_null() && !cue.is_null() {
        let species = unsafe { record.read_unaligned() };
        if species == crate::port_u02::SPECIES.get() {
            unsafe {
                bank.write(1);
                cue.write_unaligned(114);
            }
            return 1;
        }
        if species == crate::port::SPECIES.get() || species == crate::port::CAL_SPECIES.get() {
            unsafe {
                bank.write(1);
                cue.write_unaligned(113);
            }
            return 1;
        }
    }
    original!(a0, record, bank, cue)
}

pub fn install() {
    if !INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), select_battle_bgm);
    }
}
