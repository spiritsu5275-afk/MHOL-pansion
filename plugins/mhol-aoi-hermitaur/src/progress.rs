//! Progression gate for EX: Gonngenn Hermitaur (`10015113`).
//! Uses the current character's native GU quest-clear flag for G★3 (`10015103`).
//! No kill counters, inventory guesses, cached state, or save writes.
use crate::port;
use mhgu_sdk::{
    monster::species::SpeciesManager,
    quest::{QuestManager, UnlockDecision},
};

const AOI_G3: u32 = 16000301;
const AOI_EX: u32 = 16000302;

fn available(qid: u32) -> bool {
    if qid != AOI_EX {
        return true;
    }
    let base = forge::mem::text_addr();
    let player = unsafe { *((base + 0x1897f78) as *const u32) };
    let quests = unsafe { *((base + 0x188ad90) as *const u32) };
    if player == 0 || quests == 0 {
        return false;
    }
    // GU clear query routes through SDK custom quest flags, keyed by quest ID.
    let cleared: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x523da4) };
    let done = unsafe { cleared(player + 1068, AOI_G3) & 255 != 0 };
    done && SpeciesManager::current().is_some_and(|reg| reg.is_registered(port::SPECIES2))
}

extern "C" fn unlock_aoi_ex(qid: u32) -> UnlockDecision {
    if qid != AOI_EX {
        UnlockDecision::Native
    } else if available(qid) {
        UnlockDecision::Unlocked
    } else {
        UnlockDecision::Locked
    }
}

// Chained participation guard (`0x3a34a8`): prevents joining a posted EX 10015113
// before clearing G★3 10015103, matching em049-mod's two-rule accessor pattern.
#[forge::hook(offset = 0x3a34a8)]
unsafe fn aoi_entry_rule(manager: u32, table: u32, index: u32) -> u32 {
    if index < 2 && table != 0 {
        let read = |p: u32| unsafe { (p as *const u32).read_unaligned() };
        if read(table + 0x64) > 0 {
            let row = read(table + 0x6c);
            if row != 0 && read(row + 8) == AOI_EX && !available(AOI_EX) {
                return 42 + index;
            }
        }
    }
    original!(manager, table, index)
}

pub fn install() {
    if !QuestManager::current().is_some_and(|m| m.register_unlock(unlock_aoi_ex).is_ok()) {
        forge::log::prelude::error!("em151 quest unlock service unavailable");
    }
    let base = forge::mem::text_addr();
    let p = (base + 0x3a34a8) as *const u32;
    let ok = unsafe {
        let w0 = p.read();
        let w1 = p.add(1).read();
        (w0 == 0xe92d4010 && w1 == 0xe1a04002) || w0 == 0xe51ff004
    };
    if ok {
        forge::install_hook!(base, aoi_entry_rule);
    } else {
        forge::log::prelude::warn!("em151: quest rule accessor unsupported prologue");
    }
}
