//! Arbiter Estrellian (em113_02) Energy Pool, Hunter Art Gauge Drain, and 3-Tier Butterfly Kill Buff Ladder.
//!
//! Disassembly-verified MHGU 1.4 Switch ARM32 offsets:
//! - `sPlayer` manager singleton: `*(u32*)(base + 0x1885B58)`
//! - Party hunter actors (slots 0..4): `*(u32*)(mgr + 0x1C + 4 * slot)`
//! - Local hunter: `0x276278(mgr)`
//! - Hunter Art equipment ptr: `equip = *(u32*)(player + 0x13C4)`, `0xE79C8(equip + 4, slot) != 0`
//! - Hunter Art gauges: `cur = *(u16*)(player + 0x2758 + 2*slot)`, `max = *(i16*)(player + 0x275E + 2*slot)`
//! - Tier 1 SP State: `*(f32*)(player + 0x2B14)` frames (`15s = 900.0`), level `*(u8*)(player + 0x32E9)` >= 1
//! - Tier 2 Hunter's Drink (狩技饮料): `*(f32*)(player + 0x27FC)` frames (`15s = 900.0`)
//! - Tier 3 Mega Demondrug (鬼人药·大): `*(i8*)(player + 0x2802)` (`+7` atk), `*(f32*)(player + 0x2808)` frames (`30s = 1800.0`)
//! - Hit confirmation hook: `0x2F0670` (`uPlayerQuest::tryGuard`, called at `0x2ee5ac` on every confirmed incoming hit!)
//!   - `ret == 0` -> unguarded direct hit / Valor sheath hit (confirmed hit!)
//!   - `ret == 1 && *out_applied != 0` -> guarded hit with chip damage (confirmed hit!)
//!   - `ret == 1 && *out_applied == 0` -> zero-chip clean guard (no drain!)
//! - NOTE: `0x2AF7C0` (`apply_sp`), `0x2A7120` (`apply_hunters_drink`), and `0x301E90` (`apply_attack_bonus`)
//!   all use Switch ARM32 **hard-float VFP ABI** (`s0 = frames`), so we invoke them through inline ARM VFP trampolines!

use crate::port_u02;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{hunter::Hunter, monster::context::MonsterContext, sync::Shared};

core::arch::global_asm!(
    ".syntax unified",
    ".arm",
    ".fpu vfpv3",
    ".text",
    ".align 2",
    // void arbiter_call_vfp_f32(u32 r0_player, u32 r1_frames_bits, u32 r2_target_fn)
    ".global arbiter_call_vfp_f32",
    ".hidden arbiter_call_vfp_f32",
    ".type arbiter_call_vfp_f32,%function",
    "arbiter_call_vfp_f32:",
    "vmov s0, r1",
    "bx r2",
    ".align 2",
    // void arbiter_call_vfp_u32_f32(u32 r0_player, u32 r1_arg, u32 r2_frames_bits, u32 r3_target_fn)
    ".global arbiter_call_vfp_u32_f32",
    ".hidden arbiter_call_vfp_u32_f32",
    ".type arbiter_call_vfp_u32_f32,%function",
    "arbiter_call_vfp_u32_f32:",
    "vmov s0, r2",
    "mov r2, #0",
    "bx r3",
);

unsafe extern "C" {
    fn arbiter_call_vfp_f32(player: u32, frames_bits: u32, target: usize);
    fn arbiter_call_vfp_u32_f32(player: u32, arg1: u32, frames_bits: u32, target: usize);
}

static HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

const SPLAYER_MGR_OFFSET: u32 = 0x1885B58;
const LOCAL_HUNTER_FN: u32 = 0x276278;
const ART_EQUIPPED_FN: u32 = 0xE79C8;
const ART_IS_SP_FN: u32 = 0xE7A6C;
const SP_ACTIVATE_FN: u32 = 0x2AF7C0;
const HUNTERS_DRINK_FN: u32 = 0x2A7120;
const TIMED_ATK_BONUS_FN: u32 = 0x301E90;

pub const SP_BUFF_FRAMES: f32 = 900.0; // 15 seconds @ 60Hz
pub const DRINK_BUFF_FRAMES: f32 = 900.0; // 15 seconds @ 60Hz
pub const DEMONDRUG_BUFF_FRAMES: f32 = 1800.0; // 30 seconds @ 60Hz
pub const MEGA_DEMONDRUG_ATK: i8 = 7;

/// Per-move exact energy profile: `(art_drain_pct, energy_gain_pct, energy_cost_pct)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveEnergy {
    pub drain_pct: u8,
    pub gain_pct: u8,
    pub cost_pct: u8,
}

impl MoveEnergy {
    pub const ZERO: Self = Self {
        drain_pct: 0,
        gain_pct: 0,
        cost_pct: 0,
    };
}

/// Authoritative Requirement 1 table mapping Arbiter Estrellian group-3 action slots to exact
/// Hunter Art drain %, Arbiter energy gain %, and Arbiter energy cost %.
pub const fn move_energy(slot: u8) -> MoveEnergy {
    let (pct, cost) = match slot {
        131 | 132 | 149 | 134 | 135 | 133 | 136 | 154 | 144 | 137 => (8, 0),
        151 | 138 => (15, 0),
        152 | 153 | 139 => (20, 0),
        155 | 142 | 141 | 158 => (0, 15),
        156 => (0, 30),
        157 => (0, 50),
        _ => return MoveEnergy::ZERO,
    };
    MoveEnergy {
        drain_pct: pct,
        gain_pct: pct,
        cost_pct: cost,
    }
}
fn drain_rate(slot: u8, ex: bool) -> u8 {
    match slot {
        1 => {
            if ex {
                8
            } else {
                5
            }
        } // returning butterfly
        2 => {
            if ex {
                15
            } else {
                10
            }
        } // detonation
        _ => match (move_energy(slot).drain_pct, ex) {
            (8, true) => 12,
            (15, true) => 20,
            (20, true) => 25,
            (n, _) => n,
        },
    }
}

/// Co-op direct butterfly strike cost triggered during Angry melee combos.
pub const COOP_STRIKE_DIRECT_COST: f32 = 15.0;

#[derive(Clone, Copy, Default)]
struct PendingDrain {
    player_addr: u32,
    attacker_actor: u32,
    action_slot: u8,
    drain_pct: u8,
    serial: u16,
    ttl: u8,
}

#[derive(Clone, Copy, Default)]
pub struct SiphonCredit {
    pub attacker_actor: u32,
    pub gain_pct: f32,
    pub carry: bool,
    pub victim_pos: [f32; 3],
}

static PENDING_DRAINS: Shared<[PendingDrain; 4]> = Shared::new(
    [PendingDrain {
        player_addr: 0,
        attacker_actor: 0,
        action_slot: 0,
        drain_pct: 0,
        serial: 0,
        ttl: 0,
    }; 4],
);

static SIPHON_QUEUE: Shared<[Option<SiphonCredit>; 8]> = Shared::new([None; 8]);

fn party_hunters() -> [u32; 4] {
    let mut out = [0u32; 4];
    let base = forge::mem::text_addr();
    let mgr = unsafe { *((base + SPLAYER_MGR_OFFSET) as *const u32) };
    if mgr == 0 {
        return out;
    }
    for slot in 0..4usize {
        let addr = unsafe { *((mgr + 0x1C + (slot as u32) * 4) as *const u32) };
        if addr != 0
            && let Some(h) = unsafe { Hunter::from_raw(addr) }
            && h.is_quest()
        {
            out[slot] = addr;
        }
    }
    // Fallback: guarantee local hunter is included if slot scan missed
    if out.iter().all(|&a| a == 0) {
        type LocalFn = unsafe extern "C" fn(u32) -> u32;
        let f: LocalFn = unsafe { core::mem::transmute(base + LOCAL_HUNTER_FN) };
        let local = unsafe { f(mgr) };
        if local != 0
            && let Some(h) = unsafe { Hunter::from_raw(local) }
            && h.is_quest()
        {
            out[0] = local;
        }
    }
    out
}

static SEEN: Shared<[(u32, u32, u16, u8); 16]> = Shared::new([(0, 0, 0, 0); 16]);
pub fn reset() {
    SEEN.with(|s| *s = [(0, 0, 0, 0); 16]);
    PENDING_DRAINS.with(|p| *p = [PendingDrain::default(); 4]);
    SIPHON_QUEUE.with(|q| *q = [None; 8]);
}

#[inline(never)]
fn record_exact_contact(player_addr: u32, attacker_actor: u32, action_slot: u8, serial: u16) {
    let pct = drain_rate(action_slot, crate::arbiter_flies::is_ex());
    if player_addr == 0 || pct == 0 {
        return;
    }
    PENDING_DRAINS.with(|pd| {
        // Update existing entry for this player, or take first free/expired slot
        let mut target_idx: Option<usize> = None;
        for (i, entry) in pd.iter().enumerate() {
            if entry.player_addr == player_addr {
                target_idx = Some(i);
                break;
            }
            if target_idx.is_none() && (entry.ttl == 0 || entry.player_addr == 0) {
                target_idx = Some(i);
            }
        }
        let idx = target_idx.unwrap_or(0);
        pd[idx] = PendingDrain {
            player_addr,
            attacker_actor,
            action_slot,
            drain_pct: pct,
            serial,
            ttl: 4,
        };
    });
}

fn is_live_enemy_actor(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let base = forge::mem::text_addr();
    let roster = unsafe { *((base + 0x1851FE0) as *const u32) };
    if roster == 0 {
        return false;
    }
    for slot in 0..10u32 {
        let entry = unsafe { *((roster + 28 + slot * 4) as *const u32) };
        if entry == actor {
            return true;
        }
    }
    false
}

/// Composable Forge hook on `0x16bb38` (`hunter_collision(manager, hit, hunter_actor)`):
/// Receives BOTH the exact attacking contact (`*(hit + 12)` = `CONTACT_OWNER` monster actor!)
/// AND the exact defending hunter (`actor` = `uPlayerQuest`!), immune to `0x16da88` early-return chains!
#[forge::hook(offset = 0x16bb38)]
unsafe fn arbiter_hunter_collision(manager: u32, hit: u32, actor: u32) -> u32 {
    let ret = original!(manager, hit, actor);
    if hit != 0 && actor != 0 {
        let pending_hit = unsafe { *((actor + 0x31E0) as *const u8) };
        if pending_hit != 0 {
            // `mhgu-sdk`: CONTACT_OWNER is `hit + 12` (`0x0c`), whereas `hit + 176` is the defending hunter!
            let owner = unsafe { *((hit + 12) as *const u32) };
            if is_live_enemy_actor(owner)
                && let Some(ctx) = unsafe { MonsterContext::from_raw(owner) }
            {
                let act = ctx.current_action();
                let power = unsafe { *((hit + 56) as *const u16) };
                let serial = unsafe { *((hit + 52) as *const u16) };
                let slot = if ctx.kind() == port_u02::BUTTERFLY_SPECIES {
                    // em113_03 HDE rows 0 (raid), 3 (graze) and 2 (burst).
                    // Accept the P39 raid/burst powers during a staged update.
                    match power {
                        20 | 14 | 38 => 1,
                        36 | 66 => 2,
                        _ => 0,
                    }
                } else if ctx.kind() == port_u02::SPECIES && act.group == 3 && power > 0 {
                    act.slot
                } else {
                    0
                };
                if slot != 0 {
                    record_exact_contact(actor, owner, slot, serial);
                }
            }
        }
    }
    ret
}

/// Decay stale pending drain entries each frame (prevents evaded contacts from leaking into later hits).
pub fn tick_pending_drains() {
    SEEN.with(|q| {
        for e in q {
            e.3 = e.3.saturating_sub(1);
        }
    });
    PENDING_DRAINS.with(|pd| {
        for entry in pd.iter_mut() {
            if entry.ttl > 0 {
                entry.ttl -= 1;
                if entry.ttl == 0 {
                    entry.player_addr = 0;
                    entry.drain_pct = 0;
                }
            }
        }
    });
}

/// Drain queued energy siphon credits for a given Arbiter Estrellian actor.
pub fn drain_siphon_credits(actor: u32, mut f: impl FnMut(SiphonCredit)) {
    SIPHON_QUEUE.with(|q| {
        for slot in q.iter_mut() {
            if let Some(c) = *slot
                && c.attacker_actor == actor
            {
                *slot = None;
                f(c);
            }
        }
    });
}

pub(crate) fn art_is_equipped(player: u32, slot: u32) -> bool {
    let equip = unsafe { *((player + 0x13C4) as *const u32) };
    if equip == 0 {
        return false;
    }
    let base = forge::mem::text_addr();
    type EquipFn = unsafe extern "C" fn(u32, u32) -> u32;
    let f: EquipFn = unsafe { core::mem::transmute(base + ART_EQUIPPED_FN) };
    unsafe { f(equip + 4, slot) != 0 }
}

pub(crate) fn art_is_sp(player: u32, slot: u32) -> bool {
    let equip = unsafe { *((player + 0x13C4) as *const u32) };
    if equip == 0 {
        return false;
    }
    let base = forge::mem::text_addr();
    type SpFn = unsafe extern "C" fn(u32, u32) -> u32;
    let f: SpFn = unsafe { core::mem::transmute(base + ART_IS_SP_FN) };
    unsafe { f(equip + 4, slot) == 1 }
}

fn play_art_ready_chime(player: u32, is_sp: bool) {
    unsafe {
        let vtbl = *(player as *const u32);
        if vtbl == 0 {
            return;
        }
        let fn_ptr = *((vtbl + 0x380) as *const u32);
        if fn_ptr == 0 {
            return;
        }
        type ChimeFn = unsafe extern "C" fn(u32, u32, u32);
        let chime: ChimeFn = core::mem::transmute(fn_ptr);
        chime(player, 0, if is_sp { 0x282 } else { 0x281 });
    }
}

/// Deduct `pct%` of max gauge from ALL equipped Hunter Art slots of `player`.
#[inline(never)]
fn drain_all_hunter_arts(player: u32, pct: u8) -> f32 {
    if player == 0 || pct == 0 {
        return 0.;
    }
    let mut sum = 0.;
    let mut count = 0u32;
    for slot in 0..3u32 {
        if !art_is_equipped(player, slot) {
            continue;
        }
        unsafe {
            let max = ((player + 0x275e + 2 * slot) as *const i16).read_unaligned();
            let ptr = (player + 0x2758 + 2 * slot) as *mut u16;
            let cur = ptr.read_unaligned();
            if max <= 0 || cur == 0 {
                continue;
            }
            let loss = cur.min(((i32::from(max) * i32::from(pct) + 50) / 100).max(1) as u16);
            ptr.write_unaligned(cur - loss);
            sum += 100. * f32::from(loss) / f32::from(max);
            count += 1;
        }
    }
    (sum / count.max(1) as f32).min(f32::from(pct))
}

/// Returns true if ALL equipped Hunter Art slots of `player` are already at 100% (or none equipped).
fn all_hunter_arts_full(player: u32) -> bool {
    if player == 0 {
        return true;
    }
    for slot in 0..3u32 {
        if !art_is_equipped(player, slot) {
            continue;
        }
        unsafe {
            let max_v = ((player + 0x275E + 2 * slot) as *const i16).read_unaligned();
            let cur_v = ((player + 0x2758 + 2 * slot) as *const u16).read_unaligned();
            if max_v > 0 && cur_v < max_v as u16 {
                return false;
            }
        }
    }
    true
}

/// Restore `+pct%` to ALL equipped Hunter Art slots of `player`.
fn restore_all_hunter_arts(player: u32, pct: u8) {
    if player == 0 || pct == 0 {
        return;
    }
    let mut ready_chime: Option<bool> = None;
    for slot in 0..3u32 {
        if !art_is_equipped(player, slot) {
            continue;
        }
        unsafe {
            let max_v = ((player + 0x275E + 2 * slot) as *const i16).read_unaligned();
            let cur_ptr = (player + 0x2758 + 2 * slot) as *mut u16;
            if max_v <= 0 {
                continue;
            }
            let max_u = max_v as u16;
            let cur_v = cur_ptr.read_unaligned();
            let delta = ((i32::from(max_v) * i32::from(pct) + 50) / 100).max(1) as u16;
            let next_v = cur_v.saturating_add(delta).min(max_u);
            cur_ptr.write_unaligned(next_v);
            if cur_v < max_u && next_v >= max_u {
                ready_chime = Some(art_is_sp(player, slot));
            }
        }
    }
    if let Some(is_sp) = ready_chime {
        play_art_ready_chime(player, is_sp);
    }
}

/// Pure buff-ladder state decision (unit-tested!) matching Requirement 2 verbatim:
/// - No SP active        -> grant SP (15s)
/// - SP active, no Drink -> refresh SP (15s) + grant Drink (15s)
/// - SP + Drink, no Drug -> refresh SP (15s) + Drink (15s) + grant Mega Demondrug (30s)
/// - All 3 active        -> refresh SP (15s) + Drink (15s) + Mega Demondrug (30s)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyBuffTier {
    SpOnly,
    SpAndDrink,
    SpDrinkAndDemondrug,
}

pub const fn next_party_buff_tier(sp_active: bool, drink_active: bool, drug_active: bool) -> PartyBuffTier {
    if !sp_active {
        PartyBuffTier::SpOnly
    } else if !drink_active {
        PartyBuffTier::SpAndDrink
    } else {
        let _ = drug_active;
        PartyBuffTier::SpDrinkAndDemondrug
    }
}

fn apply_sp_state(player: u32, frames: f32) {
    unsafe {
        // GU 0x278eec..0x278f08 sets SP level at +0x32E9 BEFORE calling 0x2AF7C0(player, s0=frames)!
        let lv_ptr = (player + 0x32E9) as *mut u8;
        if lv_ptr.read_unaligned() == 0 {
            lv_ptr.write_unaligned(1);
        }
        let sp_ptr = (player + 0x2B14) as *mut f32;
        let cur = sp_ptr.read_unaligned();
        if !cur.is_finite() || cur < frames {
            let base = forge::mem::text_addr() as usize;
            arbiter_call_vfp_f32(player, frames.to_bits(), base + SP_ACTIVATE_FN as usize);
            let after = sp_ptr.read_unaligned();
            if !after.is_finite() || after < frames {
                sp_ptr.write_unaligned(frames);
            }
        }
        ((player + 0x2B1C) as *mut u32).write_unaligned(0);
    }
}

fn apply_hunters_drink(player: u32, frames: f32) {
    unsafe {
        let ptr = (player + 0x27FC) as *mut f32;
        let cur = ptr.read_unaligned();
        if !cur.is_finite() || cur < frames {
            let base = forge::mem::text_addr() as usize;
            arbiter_call_vfp_u32_f32(player, 0, frames.to_bits(), base + HUNTERS_DRINK_FN as usize);
            let after = ptr.read_unaligned();
            if !after.is_finite() || after < frames {
                ptr.write_unaligned(frames);
            }
        }
    }
}

fn apply_mega_demondrug(player: u32, frames: f32) {
    unsafe {
        let amt_ptr = (player + 0x2802) as *mut i8;
        let tmr_ptr = (player + 0x2808) as *mut f32;
        let cur_amt = amt_ptr.read_unaligned();
        if cur_amt < MEGA_DEMONDRUG_ATK {
            let base = forge::mem::text_addr() as usize;
            arbiter_call_vfp_u32_f32(
                player,
                MEGA_DEMONDRUG_ATK as u32,
                frames.to_bits(),
                base + TIMED_ATK_BONUS_FN as usize,
            );
            // Fallback for remote party hunters where 0x301E90's local-only check returns early
            if amt_ptr.read_unaligned() < MEGA_DEMONDRUG_ATK {
                amt_ptr.write_unaligned(MEGA_DEMONDRUG_ATK);
                tmr_ptr.write_unaligned(frames);
            }
        } else {
            let cur_t = tmr_ptr.read_unaligned();
            if !cur_t.is_finite() || cur_t < frames {
                tmr_ptr.write_unaligned(frames);
            }
        }
    }
}

/// Called whenever a player kills an `em113_03` Arbiter Butterfly (Requirement 2):
/// - If killer's equipped Hunter Art gauges are NOT all full -> restore 10% (20% for a returning carrier) to equipped slots.
/// - If killer's equipped Hunter Art gauges ARE already full -> advance/refresh 3-tier buff ladder for ALL hunters!
#[inline(never)]
pub fn on_arbiter_butterfly_killed(dead_pos: [f32; 3], charged: bool) {
    let hunters = party_hunters();
    // Pick the nearest alive hunter to the dead butterfly as the killer (in solo, always local hunter)
    let mut killer = 0u32;
    let mut best_d = f32::MAX;
    for &addr in &hunters {
        if addr == 0 {
            continue;
        }
        if let Some(h) = unsafe { Hunter::from_raw(addr) } {
            let p = h.character().position();
            let d = libm::hypotf(p[0] - dead_pos[0], p[2] - dead_pos[2]);
            if d < best_d {
                best_d = d;
                killer = addr;
            }
        }
    }
    if killer == 0 {
        return;
    }

    if !all_hunter_arts_full(killer) {
        let pct = if charged { 20 } else { 10 };
        restore_all_hunter_arts(killer, pct);
        forge::log::prelude::error!("[arbiter-gauge] FLY_KILL restore +{pct}% arts");
        return;
    }

    // All equipped Hunter Art gauges are full -> evaluate 3-tier buff ladder from killer's current buffs
    // and apply the resulting tier across ALL live hunters in the quest!
    let (sp_on, drink_on, drug_on) = unsafe {
        let sp_t = ((killer + 0x2B14) as *const f32).read_unaligned();
        let dr_t = ((killer + 0x27FC) as *const f32).read_unaligned();
        let dg_t = ((killer + 0x2808) as *const f32).read_unaligned();
        let sp = sp_t.is_finite() && sp_t > 0.0 && ((killer + 0x32E9) as *const u8).read_unaligned() > 0;
        let dr = dr_t.is_finite() && dr_t > 0.0;
        let dg = ((killer + 0x2802) as *const i8).read_unaligned() >= MEGA_DEMONDRUG_ATK
            && dg_t.is_finite()
            && dg_t > 0.0;
        (sp, dr, dg)
    };
    let tier = next_party_buff_tier(sp_on, drink_on, drug_on);
    forge::log::prelude::error!(
        "[arbiter-gauge] FLY_KILL full-arts -> party buff tier={tier:?} (prev sp={sp_on} drink={drink_on} drug={drug_on})"
    );
    for &addr in &hunters {
        if addr == 0 {
            continue;
        }
        match tier {
            PartyBuffTier::SpOnly => {
                apply_sp_state(addr, SP_BUFF_FRAMES);
            }
            PartyBuffTier::SpAndDrink => {
                apply_sp_state(addr, SP_BUFF_FRAMES);
                apply_hunters_drink(addr, DRINK_BUFF_FRAMES);
            }
            PartyBuffTier::SpDrinkAndDemondrug => {
                apply_sp_state(addr, SP_BUFF_FRAMES);
                apply_hunters_drink(addr, DRINK_BUFF_FRAMES);
                apply_mega_demondrug(addr, DEMONDRUG_BUFF_FRAMES);
            }
        }
    }
}

/// Composable Forge hook on `0x2F0670` (`uPlayerQuest::tryGuard`, called at `0x2ee5ac` on every incoming hit):
/// - `ret == 0`: hunter did NOT guard -> confirmed direct hit (or Valor sheath chip)!
/// - `ret == 1 && *out_applied != 0`: hunter guarded AND took chip damage -> confirmed hit!
/// - `ret == 1 && *out_applied == 0`: zero-chip perfect guard -> no drain!
/// Evaded i-frames & Adept dodges are filtered BEFORE `0x2ee548`, so they never drain!
#[forge::hook(offset = 0x2F0670)]
unsafe fn arbiter_confirm_player_hit(
    player: u32,
    reaction: u32,
    dmg_ptr: *mut i32,
    out_applied: *mut u8,
) -> u32 {
    let ret = original!(player, reaction, dmg_ptr, out_applied);
    let took_hit = ret == 0 || (!out_applied.is_null() && unsafe { *out_applied } != 0);
    if player != 0 {
        settle_hit(player, took_hit);
    }
    ret
}

#[inline(never)]
fn settle_hit(player: u32, took_hit: bool) {
    let Some(m) = PENDING_DRAINS.with(|p| {
        p.iter_mut()
            .find(|e| e.ttl > 0 && e.player_addr == player)
            .map(core::mem::take)
    }) else {
        return;
    };
    if !took_hit {
        return;
    }
    let duplicate = SEEN.with(|q| {
        if q.iter()
            .any(|e| e.3 > 0 && (e.0, e.1, e.2) == (player, m.attacker_actor, m.serial))
        {
            return true;
        }
        q.rotate_right(1);
        q[0] = (player, m.attacker_actor, m.serial, 90);
        false
    });
    if duplicate {
        return;
    }
    let gain = drain_all_hunter_arts(player, m.drain_pct);
    if gain <= 0. {
        return;
    }
    let victim_pos = unsafe { Hunter::from_raw(player) }
        .map(|h| h.character().position())
        .unwrap_or([0.; 3]);
    let carry = m.action_slot == 1;
    let attacker_actor = if carry {
        m.attacker_actor
    } else {
        crate::arbiter_flies::boss_actor()
    };
    if attacker_actor == 0 {
        return;
    }
    SIPHON_QUEUE.with(|q| {
        if let Some(dest) = q.iter_mut().find(|e| e.is_none()) {
            *dest = Some(SiphonCredit {
                attacker_actor,
                gain_pct: gain,
                victim_pos,
                carry,
            });
        }
    });
}
pub fn install_hooks() {
    if HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let base = forge::mem::text_addr();
    let code_col = unsafe { *((base + 0x16BB38) as *const u32) };
    let code_hit = unsafe { *((base + 0x2F0670) as *const u32) };
    let col_ok = code_col == 0xE92D4FF0 || code_col == 0xE51FF004;
    let hit_ok = code_hit == 0xE92D4BF0 || code_hit == 0xE51FF004;
    if col_ok {
        forge::install_hook!(base, arbiter_hunter_collision);
    }
    if hit_ok {
        forge::install_hook!(base, arbiter_confirm_player_hit);
    }
    forge::log::prelude::error!(
        "[arbiter-gauge] patch6 init: 0x16bb38=0x{code_col:08x}({col_ok}) 0x2F0670=0x{code_hit:08x}({hit_ok})"
    );
}

/// Helper: verify whether an actor is Arbiter Estrellian (`em113_02`).
#[allow(dead_code)]
pub fn is_arbiter(ctx: &MonsterContext<'_>) -> bool {
    ctx.kind() == port_u02::SPECIES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirement1_exact_move_energy_table() {
        for (slot, n, x) in [(131, 8, 12), (151, 15, 20), (139, 20, 25), (1, 5, 8), (2, 10, 15)] {
            assert_eq!(drain_rate(slot, false), n);
            assert_eq!(drain_rate(slot, true), x);
        }
        // Dragon attacks
        assert_eq!(
            move_energy(155),
            MoveEnergy {
                drain_pct: 0,
                gain_pct: 0,
                cost_pct: 15
            }
        );
        assert_eq!(
            move_energy(156),
            MoveEnergy {
                drain_pct: 0,
                gain_pct: 0,
                cost_pct: 30
            }
        );
        assert_eq!(
            move_energy(157),
            MoveEnergy {
                drain_pct: 0,
                gain_pct: 0,
                cost_pct: 50
            }
        );
        // Butterfly commands
        assert_eq!(
            move_energy(129),
            MoveEnergy {
                drain_pct: 0,
                gain_pct: 0,
                cost_pct: 0
            }
        );
        assert_eq!(
            move_energy(142),
            MoveEnergy {
                drain_pct: 0,
                gain_pct: 0,
                cost_pct: 15
            }
        );
        assert_eq!(
            move_energy(141),
            MoveEnergy {
                drain_pct: 0,
                gain_pct: 0,
                cost_pct: 15
            }
        );
        assert_eq!(
            move_energy(158),
            MoveEnergy {
                drain_pct: 0,
                gain_pct: 0,
                cost_pct: 15
            }
        );
        // Movement /演出
        assert_eq!(move_energy(159), MoveEnergy::ZERO);
        assert_eq!(move_energy(148), MoveEnergy::ZERO);
        assert_eq!(move_energy(145), MoveEnergy::ZERO);
        assert_eq!(move_energy(128), MoveEnergy::ZERO);
        assert_eq!(move_energy(150), MoveEnergy::ZERO);
    }

    #[test]
    fn requirement2_three_tier_buff_ladder_exact_progression() {
        // Kill 1 after full arts -> SP only (15s)
        assert_eq!(next_party_buff_tier(false, false, false), PartyBuffTier::SpOnly);
        // Kill 2 while SP active -> SP (15s) + Hunter's Drink (15s)
        assert_eq!(
            next_party_buff_tier(true, false, false),
            PartyBuffTier::SpAndDrink
        );
        // Kill 3 while SP + Drink active -> SP (15s) + Drink (15s) + Mega Demondrug (30s)
        assert_eq!(
            next_party_buff_tier(true, true, false),
            PartyBuffTier::SpDrinkAndDemondrug
        );
        // Kill 4+ while all 3 active -> refresh all 3, no new tier
        assert_eq!(
            next_party_buff_tier(true, true, true),
            PartyBuffTier::SpDrinkAndDemondrug
        );
        // If SP expired while Drink stayed up -> restarts at SP
        assert_eq!(next_party_buff_tier(false, true, false), PartyBuffTier::SpOnly);
    }
}
