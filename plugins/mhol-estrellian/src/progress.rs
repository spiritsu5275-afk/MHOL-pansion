//! Shared by the counter, board and final departure check. No save writes.
use crate::{arbiter::EX_QUEST_NUMBER, port, port_u02};
use mhgu_sdk::{
    monster::species::SpeciesManager,
    quest::{QuestManager, UnlockDecision},
};

const STAR: u32 = 16000101;
const DOOM: u32 = 16000102;
const ARBITER: u32 = 16000103;

// Use GU's clear query on the *current* character. The installed SDK
// intercepts this call and stores custom clears by quest number. Simple
// bitmap reads would both miss those clears and confuse reordered mods.
fn recorded(required: u8) -> bool {
    let base = forge::mem::text_addr();
    let player = unsafe { *((base + 0x1897f78) as *const u32) };
    let quest = unsafe { *((base + 0x188ad90) as *const u32) };
    if player == 0 || quest == 0 {
        return false;
    }
    let cleared: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x523da4) };
    [STAR, DOOM, ARBITER, EX_QUEST_NUMBER][usize::from(required - 1)..]
        .iter()
        .any(|&qid| unsafe { cleared(player + 0x42c, qid) & 0xff != 0 })
}

pub fn locked(qid: u32) -> bool {
    let required = match qid {
        DOOM => 1,
        ARBITER => 2,
        EX_QUEST_NUMBER => 3,
        _ => return false,
    };
    // Credited kills are keyed by packed species, not by the position
    // of the quest. In particular P44/P45 had no Doom quest in row two.
    // Both Arbiter hunts share species 625. Either preserves EX access.
    if let Some(manager) = SpeciesManager::current() {
        for (tier, kind) in [(3, port_u02::SPECIES), (2, port::CAL_SPECIES), (1, port::SPECIES)] {
            if tier >= required && manager.hunting_record(kind).is_some_and(|r| r.slain > 0) {
                return false;
            }
        }
    }
    !recorded(required)
}

extern "C" fn counter(qid: u32) -> UnlockDecision {
    if locked(qid) {
        UnlockDecision::Locked
    } else {
        // Retain manifest species, map and other SDK eligibility checks.
        UnlockDecision::Native
    }
}

pub fn install() {
    if !QuestManager::current().is_some_and(|m| m.register_unlock(counter).is_ok()) {
        forge::log::prelude::warn!("estrellian: quest counter service unavailable, participation checks remain active");
    }
}
