//! P25 progression uses the current character's completed quests only.
//! No kill counters, inventory guesses, cached character state or save writes.
use crate::port;
use mhgu_sdk::{
    monster::species::SpeciesManager,
    quest::{QuestManager, UnlockDecision},
};
const BLUE: u32 = 16000201;
const RED: u32 = 16000202;
const EX: u32 = 16000203;

fn available(qid: u32) -> bool {
    if !matches!(qid, RED | EX) {
        return true;
    }
    let base = forge::mem::text_addr();
    let player = unsafe { *((base + 0x1897f78) as *const u32) };
    let quests = unsafe { *((base + 0x188ad90) as *const u32) };
    if player == 0 || quests == 0 {
        return false;
    }
    // GU clear query goes through SDK custom quest flags, keyed by quest ID.
    let cleared: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x523da4) };
    let done = |id| unsafe { cleared(player + 1068, id) & 255 != 0 };
    done(BLUE)
        && (qid != EX || done(RED))
        && SpeciesManager::current().is_some_and(|registry| {
            registry.is_registered(port::CAL_SPECIES)
                && (qid != EX || registry.is_registered(port::SPECIES))
        })
}
extern "C" fn unlock_beetles(qid: u32) -> UnlockDecision {
    if !matches!(qid, RED | EX) {
        UnlockDecision::Native
    } else if available(qid) {
        UnlockDecision::Unlocked
    } else {
        UnlockDecision::Locked
    }
}

// The Estrellian plugin owns the shared participation evaluator. Use GU's
// two-rule accessor instead, without replacing that plugin's hook. When a
// locked post is received, require both Hunter and Prowler, an impossible
// combination. The real conditions and rank checks remain intact once open.
#[forge::hook(offset = 0x3a34a8)]
unsafe fn beetle_entry_rule(manager: u32, table: u32, index: u32) -> u32 {
    if index < 2 && table != 0 {
        let read = |p: u32| unsafe { (p as *const u32).read_unaligned() };
        if read(table + 0x64) > 0 {
            let row = read(table + 0x6c);
            if row != 0 && !available(read(row + 8)) {
                return 42 + index;
            }
        }
    }
    original!(manager, table, index)
}
pub fn install() {
    if !QuestManager::current().is_some_and(|m| m.register_unlock(unlock_beetles).is_ok()) {
        forge::log::prelude::error!("em149 quest service unavailable");
    }
    let base = forge::mem::text_addr();
    let p = (base + 0x3a34a8) as *const u32;
    let ok = unsafe {
        let w0 = p.read();
        let w1 = p.add(1).read();
        (w0 == 0xe92d4010 && w1 == 0xe1a04002) || w0 == 0xe51ff004
    };
    if ok {
        forge::install_hook!(base, beetle_entry_rule);
    } else {
        forge::log::prelude::warn!("em149: quest rule accessor already in use");
    }
}
