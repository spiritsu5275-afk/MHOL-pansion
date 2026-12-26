//! Folded S/R equipment records, Hunter Art charge and Bitter Affinity (GU 1.4).
use crate::arbiter_gauge::{art_is_equipped, art_is_sp};
use core::ffi::c_void;
use mhgu_sdk::weapon::EquippedWeapon;
use mhgu_sdk::{
    equipment::{EquipmentManager, EquipmentTarget, InstanceHandle, ParamView, traits::*},
    hunter::Hunter,
    sync::Shared,
};

const RESET: u32 = 0x299438;
const TICK: u32 = 0x29e598;
const SP_USE: u32 = 0x2ac4bc;
include!("arbiter_soul.rs");
fn get<T: Copy>(at: u32) -> T {
    unsafe { (at as *const T).read_unaligned() }
}
fn equip(h: u32) -> u32 {
    get(h + 5060)
}
#[inline(never)]
fn r_parts(h: u32) -> u32 {
    if h == 0 || get::<u8>(h + 5068) & 8 != 0 {
        return 0;
    }
    let e = equip(h);
    if e == 0 {
        return 0;
    }
    armor_mask(e + 68)
}
fn armor_mask(first: u32) -> u32 {
    let mut mask = 0;
    for i in 0..5 {
        let rec = first + 44 * i;
        let flags = get::<u16>(rec + 4);
        let id = get::<u16>(rec + 6);
        if flags & 31 != i as u16 + 1 {
            continue;
        }
        // The smithy retains the S id, storing the upgrade as level 1.
        // Offset 8 is the appearance override and is never a set piece.
        if (matches!(id, 60014 | 60015) && (flags >> 5) & 31 == 1) || matches!(id, 60016 | 60017) {
            mask |= 1 << i;
        }
    }
    mask
}
#[inline(never)]
fn tier(mask: u32) -> u8 {
    match mask.count_ones() {
        5 => 5,
        3 | 4 => 3,
        _ => 0,
    }
}
#[derive(Clone, Copy)]
struct Charge {
    actor: u32,
    gear: u32,
    quest: u32,
    left: f32,
    art: u16,
    slot: u32,
    soul: Soul,
}
const EMPTY: Charge = Charge {
    actor: 0,
    gear: 0,
    quest: 0,
    left: 0.,
    art: 0,
    slot: 3,
    soul: Soul::EMPTY,
};
// GU consumes the slot on the local player's machine only. Keep local
// timers out of the SP state shared by the entire party.
static STATE: Shared<Charge> = Shared::new(EMPTY);
fn quest() -> u32 {
    let m = get::<u32>(forge::mem::text_addr() + 0x188ad90);
    if m == 0 { 0 } else { get(m + 164) }
}
fn same(s: &Charge, h: u32) -> bool {
    s.actor == h && s.gear == equip(h) && s.quest == quest()
}
// GU hunterArtsData.hta offsets 17/18 are the displayed normal/SP cost bands.
const BANDS: &[[u8; 2]] = &include!("art_bands.in");
#[derive(Clone, Copy)]
struct Target {
    slot: u32,
    id: u16,
    need: u32,
    band: usize,
}
fn target(h: u32) -> Option<Target> {
    let eq = equip(h);
    if eq == 0 {
        return None;
    }

    for i in 0..3 {
        let need = get::<i16>(h + 0x275e + 2 * i);
        if need <= 0 || !art_is_equipped(h, i) || !art_is_sp(h, i) {
            continue;
        }
        let id = get::<u16>(eq + 0x240 + 2 * i);
        let need = need as u32;
        let band = BANDS
            .get(id as usize)
            .filter(|_| id != 0)
            .map(|b| 4 - b[1] as usize)
            .unwrap_or(match need {
                0..=299 => 0,
                300..=599 => 1,
                600..=999 => 2,
                1000..=1299 => 3,
                _ => 4,
            });
        return Some(Target {
            slot: i,
            id,
            need,
            band,
        });
    }
    None
}
fn gauge_step(h: u32, t: Target) -> u8 {
    let n = u32::from(get::<u16>(h + 0x2758 + 2 * t.slot));
    if n >= t.need {
        3
    } else if n * 2 >= t.need {
        2
    } else if n * 4 >= t.need {
        1
    } else {
        0
    }
}
// Same actor method GU uses to suppress charging an art during its effect (2A2854).
fn art_running(h: u32, id: u16) -> bool {
    let vt = get::<u32>(h);
    if vt == 0 || id == 0 {
        return false;
    }
    let f = get::<u32>(vt + 0x198);
    if f == 0 {
        return false;
    }
    let active: unsafe extern "C" fn(u32, u32) -> u32 = unsafe { core::mem::transmute(f) };
    unsafe { active(h, id as u32) != 0 }
}
fn local(h: u32) -> bool {
    unsafe { Hunter::local().is_some_and(|x| x.actor_address() == h) }
}
#[forge::hook(offset = 0x2ac4bc)]
unsafe fn consume_art(h: u32) -> u32 {
    let slot = get::<u32>(h + 0x2754);
    let mask = r_parts(h);
    // GU writes cur[slot] before checking the selected art. With sentinel
    // 3 this would clear need[0]. Drop duplicate local consumes.
    if tier(mask) >= 3
        && local(h)
        && (slot >= 3
            || get::<i16>(h + 0x2758 + 2 * slot) <= 0
            || get::<i16>(h + 0x275e + 2 * slot) <= 0)
    {
        if slot < 3 {
            set(h + 0x2754, 3u32);
        }
        return 0;
    }
    let selected = if slot < 3 && tier(mask) >= 3 && local(h) {
        target(h).filter(|t| t.slot == slot && gauge_step(h, *t) == 3)
    } else {
        None
    };
    let ret = original!(h);
    if let Some(t) = selected
        && get::<u16>(h + 0x2758 + 2 * slot) == 0
        && get::<u32>(h + 0x2754) == 3
    {
        STATE.with(|s| {
            if !same(s, h) {
                *s = EMPTY;
            }
            s.actor = h;
            s.gear = equip(h);
            s.quest = quest();
            s.left = [20., 30., 60., 120., 150.][t.band] * 60.;
            s.art = t.id;
            s.slot = slot;

            if mask == 31 {
                s.soul.grant(t.band);
            } else {
                s.soul = Soul::EMPTY;
            }
        });
    }
    ret
}
// Only the manual "turn SP on" branch of the arts menu. Keep other
// presets intact while loading gear. GU sets the new bit at SELECT + 8.
const SELECT: u32 = 0x549d54;
extern "C" fn select_art(calc: u32, i: u32) -> u32 {
    if calc != 0 && i < 3 && is_current_calc(calc) && tier(armor_mask(calc + 64)) >= 3 {
        set(calc + 0x242, get::<u16>(calc + 0x242) & !7);
    }
    forge::mem::text_addr() + SELECT + 8
}
#[unsafe(naked)]
unsafe extern "C" fn select_sp() {
    core::arch::naked_asm!(
        ".fpu vfpv3",
        "mov r8,#1",
        "add r0,r0,#4",
        "push {{r0-r3,ip,lr}}",
        "vpush {{d0-d7}}",
        "bl {select}",
        "vpop {{d0-d7}}",
        "str r0,[sp,#16]",
        "pop {{r0-r3,ip,lr}}",
        "bx ip",select=sym select_art);
}
// Effective SP selection. Only apply to the local active R set. GU keeps the
// stored Alchemy preset, including extra flags, when changing sets.
#[forge::hook(offset = 0xe7a6c)]
unsafe fn sp_slot(calc: u32, i: u32) -> u32 {
    let result = original!(calc, i);
    if result == 0
        || i == 0
        || i >= 3
        || calc == 0
        || tier(armor_mask(calc + 64)) < 3
        || !is_current_calc(calc)
    {
        return result;
    }
    let bits = get::<u16>(calc + 0x242);
    for prev in 0..i {
        if bits & (1 << prev) != 0 && get::<u16>(calc + 0x23c + 2 * prev) != 0 {
            return 0;
        }
    }
    result
}
// The native art widget supplies the group and member for its fill at
// +0x90 and +0x94. Restore its previous vertex colors when it ceases to be
// the SP target. Never write through a cached node from a previous layout.
#[derive(Clone, Copy)]
struct Tint {
    node: u32,
    orig: [u32; 4],
    ours: [u32; 4],
}
static TINT: Shared<[Option<Tint>; 3]> = Shared::new([None; 3]);
#[forge::hook(offset = 0x64cdc8)]
unsafe fn hud(widget: u32) -> u32 {
    let result = original!(widget);
    let i = get::<u32>(widget + 0x88);
    let layout = get::<u32>(widget + 36);
    if i >= 3 || layout == 0 || get::<u8>(widget + 0xe5) != 0 {
        return result;
    }
    let group = get::<u32>(widget + 0x90);
    let part = get::<u32>(widget + 0x94);
    if group >= 1024 || part >= 256 {
        return result;
    }
    let base = forge::mem::text_addr();
    let lookup: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x545a78) };
    let node = unsafe { lookup(layout, group) };
    if node == 0 {
        return result;
    }
    let count: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(base + 0xa38ffc) };
    if part >= unsafe { count(node) } {
        return result;
    }
    let members = get::<u32>(node + 216);
    if members == 0 {
        return result;
    }
    let poly = get::<u32>(members + 4 * part);
    if poly == 0 || !matches!(get::<u32>(poly).wrapping_sub(base), 0x176c744 | 0x178fc48) {
        return result;
    }
    let color = unsafe { mhgu_sdk::hunter::local() }.and_then(|h| {
        if tier(r_parts(h)) < 3 {
            return None;
        }
        target(h)
            .filter(|t| t.slot == i)
            .map(|t| match gauge_step(h, t) {
                0 => 0xffffff,
                1 => 0x24eaff,
                _ => 0x2285ff,
            })
    });
    let current = get::<[u32; 4]>(poly + 164);
    let colors = TINT.with(|cache| {
        let entry = &mut cache[i as usize];
        let orig = entry
            .take()
            .filter(|t| t.node == poly && t.ours == current)
            .map_or(current, |t| t.orig);
        if let Some(rgb) = color {
            let ours = orig.map(|rgba| (rgba & 0xff000000) | rgb);
            *entry = Some(Tint {
                node: poly,
                orig,
                ours,
            });
            ours
        } else {
            orig
        }
    });
    let corner: unsafe extern "C" fn(u32, *const u32, u32) =
        unsafe { core::mem::transmute(base + 0xa4e0b8) };
    for (j, c) in colors.iter().enumerate() {
        if current[j] != *c {
            unsafe { corner(poly, c, j as u32) }
        }
    }
    result
}

// Never inherit the previous quest's remaining time when the allocator
// reuses the same hunter, equipment and quest descriptor addresses.
extern "C" fn reset(h: u32) -> u32 {
    if STATE.with(|s| {
        if s.actor != h {
            return false;
        }
        if s.gear == equip(h) && s.soul.armed {
            s.soul.panel(h, false);
        }
        *s = EMPTY;
        true
    }) {
        clear_fx();
    }
    forge::mem::text_addr() + RESET + 8
}
#[unsafe(naked)]
unsafe extern "C" fn reset_sp() {
    core::arch::naked_asm!(
        ".fpu vfpv3",
        "push {{r0-r3,ip,lr}}",
        "vpush {{d0-d7}}",
        "mov r0,fp",
        "bl {callback}",
        "vpop {{d0-d7}}",
        "str r0,[sp,#16]",
        "pop {{r0-r3,ip,lr}}",
        "movw r0,#0x2754",
        "str r1,[fp,r0]",
        "bx ip",callback=sym reset);
}
extern "C" fn update(h: u32) -> u32 {
    if local(h) {
        let mask = r_parts(h);
        let dt = get::<f32>(h + 28);
        if get::<i16>(h + 5078) <= 0 || tier(mask) < 3 {
            if STATE.with(|s| {
                if s.actor == 0 {
                    return false;
                }
                if same(s, h) && s.soul.armed {
                    s.soul.panel(h, false);
                }
                *s = EMPTY;
                true
            }) {
                clear_fx();
            }
        } else if dt.is_finite() && dt > 0. {
            let choice = target(h);
            let key = choice.map(|t| (t.slot, t.id));
            let running = choice.is_some_and(|t| art_running(h, t.id));
            let (mut soul, clear) = STATE.with(|s| {
                let clear = !same(s, h) || (s.art != 0 && key != Some((s.slot, s.art)));
                if clear {
                    if s.actor == h && s.gear == equip(h) && s.soul.armed {
                        s.soul.panel(h, false);
                    }
                    *s = Charge {
                        actor: h,
                        gear: equip(h),
                        quest: quest(),
                        ..EMPTY
                    };
                }
                if !running {
                    s.left = (s.left - dt).max(0.);
                }
                (s.soul, clear)
            });
            if clear {
                clear_fx();
            }
            if mask == 31 {
                soul.tick(h, dt, choice);
            } else if soul.count > 0
                || soul.flights.iter().any(Option::is_some)
                || soul.armed
                || soul.sp
                || soul.down
            {
                if soul.armed {
                    soul.panel(h, false);
                }
                soul = Soul::EMPTY;
                clear_fx();
            }
            STATE.with(|s| s.soul = soul);
        }
    }
    forge::mem::text_addr() + TICK + 8
}
// Right before the native personal SP timer is updated. Restore the two
// displaced instructions, leaving GU's SP timer and multiplier untouched.
#[unsafe(naked)]
unsafe extern "C" fn update_sp() {
    core::arch::naked_asm!(
        ".fpu vfpv3",
        "push {{r0-r3,ip,lr}}",
        "vpush {{d0-d7}}",
        "mov r0,r4",
        "bl {tick}",
        "vpop {{d0-d7}}",
        "str r0,[sp,#16]",
        "pop {{r0-r3,ip,lr}}",
        "movw r0,#0x2b14",
        "vmov.f32 s0,#1.0",
        "bx ip",tick=sym update);
}
unsafe extern "C" fn instantiate(_: EquipmentTarget, _: *const ParamView) -> InstanceHandle {
    1
}
unsafe extern "C" fn roll(_: InstanceHandle, raw: *mut TraitCritContext) {
    let Some(c) = (unsafe { raw.as_mut() }) else {
        return;
    };
    if c.hit_data == 0 {
        return;
    }
    let h = c.player;
    let mask = r_parts(h);
    if tier(mask) < 3 || c.target.sub_kind as u32 != mask.trailing_zeros() {
        return;
    }
    let (held, forced, panel) = STATE.with(|s| {
        if !same(s, h) {
            return (false, false, false);
        }
        let forced =
            mask == 31 && s.soul.armed && c.monster != 0 && get::<u8>(c.hit_data + 50) & 2 != 0;
        let mut panel = false;
        if forced {
            let raw = s.soul.previous;
            panel = raw > 0 && get::<i16>(equip(h) + 800) == Soul::boosted(raw);
            s.soul.panel(h, false);
            s.soul.hit(c);
            s.soul.armed = false;
        }
        (s.left > 0., forced, panel)
    });
    if forced {
        // Apply only to this physical strike. Do not boost subsequent hits of a combo.
        c.crit_result = 2;
        // GU reads the battle field before rolling affinity (169548).
        // Allow for an attack processed before the next stat copy.
        c.crit_multiplier = if panel { 2. } else { 2.2 };
        return;
    }
    if c.crit_result != 1 || c.crit_multiplier != 0.75 {
        return;
    }
    let step = if held {
        3
    } else {
        target(h).map_or(0, |t| gauge_step(h, t))
    };
    let seed = get::<u16>(c.hit_data + 146);
    let draw = (((seed & 0xcccc) >> 2) | ((seed << 2) & 0xcccc)) % 100;
    // Native successes already have result 2. Use the same roll for all pieces,
    // including the three 3-point pieces which have only 9 skill points.
    if draw < [25, 35, 40, 50][step as usize] {
        c.crit_result = 2;
        c.crit_multiplier = 2.;
    }
}
// WeaponRegistry::equipped() describes this machine's current weapon only.
// Restrict its use to the actual local cEquip, never the comparison copy or
// another hunter. GU can refresh the village equipment without an actor.
fn is_current_calc(calc: u32) -> bool {
    let mgr = get::<u32>(forge::mem::text_addr() + 0x1885b58);
    if mgr == 0 || get::<u8>(mgr + 40028) != 0 {
        return false;
    }
    if calc == mgr + 124 + 4 {
        return true;
    }
    unsafe { mhgu_sdk::hunter::local() }.is_some_and(|h| {
        let e = equip(h);
        e != 0 && calc == e + 4 && get::<u8>(h + 5068) & 8 == 0
    })
}
unsafe extern "C" fn power_stats(_: InstanceHandle, raw: *mut TraitStatsContext) {
    let Some(c) = (unsafe { raw.as_mut() }) else {
        return;
    };
    let calc = c.equip_calc;
    if calc == 0 {
        return;
    }
    // One callback per piece. Use the first R part for the whole set.
    let mask = armor_mask(calc + 64);
    if tier(mask) < 3
        || u32::from(c.target.sub_kind) != mask.trailing_zeros()
        || !is_current_calc(calc)
    {
        return;
    }
    if mask == 31
        && let Some(h) = unsafe { mhgu_sdk::hunter::local() }
        && equip(h) + 4 == calc
    {
        if get::<f32>(h + 0x2b14) > 0. {
            c.attack = Soul::boosted(c.attack);
            for res in &mut c.resistances {
                *res = res.saturating_add(50);
            }
        }
        STATE.with(|s| {
            if same(s, h) && s.soul.armed {
                s.soul.previous = c.attack;
                c.attack = Soul::boosted(c.attack);
            }
        });
    }
    // The SDK projects custom styles onto native weapon classes. Resolve
    // those separately, using the GU stat calculation for native gear so
    // switching weapons does not pick up the previous menu selection.
    let eligible = match EquipmentManager::current().and_then(|m| m.weapons().equipped()) {
        // Heavy Bowgun, Insect Glaive, Charge Blade.
        Some(EquippedWeapon::Native(_)) => matches!(c.weapon_kind, 4 | 13 | 14),
        // Magnet Spike, Tonfa, Accel Axe.
        Some(EquippedWeapon::Custom(id)) => matches!(id.get(), 16..=18),
        None => false,
    };
    if eligible {
        c.affinity = if mask == 31 { -100 } else { -50 };
    }
}
static POWER: TraitTemplate = {
    let mut t = TraitTemplate::new(c"estrellian:arbiter_power", &[], instantiate);
    t.on_crit_roll = Some(roll);
    t.on_stats = Some(power_stats);
    t
};
pub fn install() {
    let base = forge::mem::text_addr();
    if get::<u32>(base + RESET) != 0xe3020754
        || get::<u32>(base + RESET + 4) != 0xe78b1000
        || get::<u32>(base + SELECT) != 0xe3a08001
        || get::<u32>(base + SELECT + 4) != 0xe2800004
        || get::<u32>(base + 0xe7a6c) != 0xe1a02000
        || get::<u32>(base + 0xe7a70) != 0xe3a00000
        || get::<u32>(base + 0x64cdc8) != 0xe92d4070
        || get::<u32>(base + 0x64cdcc) != 0xe1a04000
        || get::<u32>(base + TICK) != 0xe3020b14
        || get::<u32>(base + TICK + 4) != 0xeeb70a00
        || get::<u32>(base + SP_USE) != 0xe92d4bf0
        || get::<u32>(base + SP_USE + 4) != 0xe28db018
    {
        forge::log::prelude::error!("arbiter set: unsupported SP code");
        return;
    }
    if !EquipmentManager::current()
        .is_some_and(|m| m.traits().register_template(&POWER).is_ok())
    {
        forge::log::prelude::error!("arbiter set: missing trait registry");
        return;
    }
    unsafe {
        forge::sys::hook::forge_hook_create(
            (base + SELECT) as *const c_void,
            select_sp as *const c_void,
            core::ptr::null_mut(),
        );
        forge::sys::hook::forge_hook_create(
            (base + RESET) as *const c_void,
            reset_sp as *const c_void,
            core::ptr::null_mut(),
        );
        forge::sys::hook::forge_hook_create(
            (base + TICK) as *const c_void,
            update_sp as *const c_void,
            core::ptr::null_mut(),
        );
    }
    forge::install_hook!(base, consume_art);
    forge::install_hook!(base, sp_slot);
    forge::install_hook!(base, hud);
    bind_soul();
}
