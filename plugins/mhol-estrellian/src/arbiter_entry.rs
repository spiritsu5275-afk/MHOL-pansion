//! GU 1.4 checks both participation conditions at the counter (54C130),
//! on the board (780728) and again before departure (54CE08).
use crate::arbiter::EX_QUEST_NUMBER;
use mhgu_sdk::{equipment::EquipmentManager, weapon::EquippedWeapon};

const CHECK: u32 = 0x3bcac4;

fn restricted(table: u32) -> bool {
    if table == 0 {
        return false;
    }
    // Follow GU's row 0 lookup (39B848, 3BA5B0). Never use a cached
    // quest number here: the board may be showing a different post.
    let word = |addr: u32| unsafe { (addr as *const u32).read_unaligned() };
    if word(table + 0x64) == 0 {
        return false;
    }
    let row = word(table + 0x6c);
    if row == 0 {
        return false;
    }
    let qid = word(row + 8);
    if crate::progress::locked(qid) {
        return true;
    }
    if qid != EX_QUEST_NUMBER {
        return false;
    }
    // WPN9 distinguishes the actual custom class from its GU proxy.
    // 16 Magnet Spike, 17 Tonfa, 18 Accel Axe.
    matches!(
        EquipmentManager::current().and_then(|m| m.weapons().equipped()),
        Some(EquippedWeapon::Custom(id)) if matches!(id.get(), 16..=18)
    )
}

#[forge::hook(offset = 0x3bcac4)]
unsafe fn condition(
    manager: u32,
    table: u32,
    index: u32,
    rank: u32,
    hunter: u32,
    rule: u32,
) -> u32 {
    if restricted(table) {
        return 0;
    }
    original!(manager, table, index, rank, hunter, rule)
}

pub fn install() {
    let base = forge::mem::text_addr();
    let code = (base + CHECK) as *const u32;
    if unsafe { code.read() == 0xe92d48f0 && code.add(1).read() == 0xe1a06003 } {
        forge::install_hook!(base, condition);
    } else {
        forge::log::prelude::error!("estrellian: unsupported quest condition check");
    }
}
