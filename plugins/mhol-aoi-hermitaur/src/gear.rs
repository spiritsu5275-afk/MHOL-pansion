//! Aoi Hermitaur (em151_02) armor runtime:
//! 1. Chained `0x28715c` hair occlusion for helmets 972..=975 (GU spec compliant).
//! 2. 3-piece ("葵晶散射") & 5-piece ("葵晶爆裂") parabolic crystal proc set bonus
//!    powered by standalone `BankSource` (`effect\em151_fx\bank`) + `OwnedEffect`.
//! 3. Clean scene-exit teardown via `0x16abac` (`after_expand`) so all monster and
//!    gear particle units & bank references unload cleanly after every hunt.
use crate::{crystals, icicles, unit::OwnedEffect};
use alloc::vec::Vec;
use mhgu_sdk::{
    combat::collision::hurt::HurtScene,
    equipment::{
        EquipmentManager, EquipmentTarget, InstanceHandle, ParamView,
        effects::{EffectTemplate, PartUpdateContext},
        traits::*,
    },
    geometry::Angle,
    hunter::Hunter,
    particle::{Anchor, BankSource},
    sync::Shared,
};

type Pos = [f32; 3];

const ARMOR_FIRST: u16 = 60050;
const ARMOR_LAST: u16 = 60053;
const HELM_MODEL_FIRST: u32 = 60050;
const HELM_MODEL_LAST: u32 = 60053;
const HAIR_VIS_UPDATE: u32 = 0x28715c;

const GRAVITY: f32 = 1900.0; // Matches Aoi Hermitaur crystals.rs
const MAX_CRYSTALS: usize = 8;
const ICD_3PC: f32 = 36.0; // 0.60 s
const ICD_5PC: f32 = 27.0; // 0.45 s
const ARTILLERY_EXPERT: u32 = 175; // 炮术王
const ARTILLERY_NOVICE: u32 = 176; // 炮术师

/// Standalone gear crystal FX archive (`arc\mhol\em151_fx.arc`):
///   route 0: flight crystal (2 layers)
///   route 1: ground crystal explosion (5 layers)
static GEAR_FX: BankSource =
    BankSource::new(cr"effect\em151_fx\bank", &[0, 0, 2, 0, 2, 0, 5, 0]);

fn get<T: Copy>(a: u32) -> T {
    unsafe { (a as *const T).read_unaligned() }
}

fn local(h: u32) -> bool {
    h != 0 && unsafe { Hunter::local().is_some_and(|x| x.actor_address() == h) }
}

/// Count equipped Aoi Hermitaur armor pieces (1372..=1375; G★3 & EX S mix freely).
/// Returns `(tier, leader_slot)`: tier 0 (<3), 1 (3..4 pcs), 2 (5 pcs).
fn set_info(h: u32) -> (u8, u32) {
    if h == 0 || (get::<u8>(h + 5068) & 8) != 0 {
        return (0, 0);
    }
    let e = get::<u32>(h + 5060);
    if e == 0 {
        return (0, 0);
    }
    let mut bits = 0u32;
    for i in 0..5u32 {
        let p = e + 68 + 44 * i;
        let flags = get::<u16>(p + 4);
        if (flags & 31) != (i as u16 + 1) {
            continue;
        }
        let id = get::<u16>(p + 6);
        if (ARMOR_FIRST..=ARMOR_LAST).contains(&id) {
            bits |= 1 << i;
        }
    }
    let count = bits.count_ones();
    let tier = if count >= 5 {
        2
    } else if count >= 3 {
        1
    } else {
        0
    };
    (tier, bits.trailing_zeros())
}

fn attr(h: u32, field: u32) -> u32 {
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x27c708) };
    unsafe { f(h, field) }
}

fn water_panel(h: u32) -> u32 {
    for k in 0..2 {
        if attr(h, 17 + k) == 2 {
            let live = attr(h, 19 + k) as i16;
            let val = if live > 0 {
                live
            } else {
                attr(h, 2 + k) as i16
            };
            return (val.max(0) as u32).min(1000);
        }
    }
    0
}

fn attack_panel(h: u32) -> u32 {
    let raw = attr(h, 0) as i16;
    (raw.max(0) as u32).min(1000)
}

#[inline(never)]
fn emit_burst(p: Pos, yaw: u16, scale: f32) {
    unsafe {
        GEAR_FX.emit(
            1,
            Anchor::ScaledWorld {
                position: p,
                angles: [0, yaw, 0],
                scale,
            },
        );
    }
}

#[inline(never)]
fn spawn_flight(p: Pos, yaw: u16, scale: f32) -> OwnedEffect {
    OwnedEffect::emit_from(
        &GEAR_FX,
        0,
        Anchor::ScaledWorld {
            position: p,
            angles: [0, yaw, 0],
            scale,
        },
    )
}

struct GearCrystal {
    p: Pos,
    v: Pos,
    floor: f32,
    frames: f32,
    yaw: u16,
    area: u8,
    tier: u8,
    damage: u16,
    fx: OwnedEffect,
}

#[derive(Default)]
struct State {
    key: [u32; 3],
    icd: f32,
    rng: u32,
    last_hit: Option<(u32, u32, u16, u16)>,
    crystals: Vec<GearCrystal>,
}

static STATE: Shared<Option<State>> = Shared::new(None);

fn state_key(h: u32) -> [u32; 3] {
    let m = get::<u32>(forge::mem::text_addr() + 0x188ad90);
    [h, get(h + 5060), if m != 0 { get(m + 164) } else { 0 }]
}

impl State {
    fn next_u32(&mut self, mix: u32) -> u32 {
        let mut x = self.rng ^ mix ^ 0x9e3779b9;
        if x == 0 {
            x = 0x1510_0663;
        }
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }
}

unsafe extern "C" fn instantiate(_: EquipmentTarget, _: *const ParamView) -> InstanceHandle {
    1
}

/// Triggered on hunter melee/ranged attack hit (`on_crit_roll`).
/// Rolls 3pc (25% / 38% heavy) or 5pc (50% / 70% heavy) parabolic crystal launches.
unsafe extern "C" fn strike(_: InstanceHandle, raw: *mut TraitCritContext) {
    let Some(c) = (unsafe { raw.as_ref() }) else {
        return;
    };
    let h = c.player;
    if c.hit_data == 0 || c.monster == 0 || !local(h) {
        return;
    }
    let (tier, leader) = set_info(h);
    if tier == 0 || leader != c.target.sub_kind as u32 {
        return;
    }
    let mv = get::<u16>(c.hit_data + 80);
    if mv == 0 {
        return;
    }
    let Some(actor) = (unsafe { Hunter::from_raw(h) }) else {
        return;
    };
    if !actor.is_quest() || !unsafe { actor.is_alive() } {
        return;
    }

    let tag = (
        c.monster,
        c.hit_data,
        get::<u16>(c.hit_data + 52),
        get::<u16>(c.hit_data + 146),
    );
    let key = state_key(h);
    let heavy = mv >= 45;
    let chance: u32 = match (tier, heavy) {
        (2, true) => 70,
        (2, false) => 50,
        (1, true) => 38,
        _ => 25,
    };

    // Roll & reserve ICD inside lock; perform GU FX spawn outside lock!
    let (old_state, roll_seed) = STATE.with(|slot| {
        let mut old = None;
        if slot.as_ref().is_none_or(|s| s.key != key) {
            old = slot.take();
            *slot = Some(State {
                key,
                ..Default::default()
            });
        }
        let s = slot.as_mut().unwrap();
        if s.last_hit == Some(tag) || s.icd > 0. {
            return (old, None);
        }
        s.last_hit = Some(tag);
        let r = s.next_u32(c.monster ^ u32::from(tag.2) ^ (u32::from(mv) << 16));
        if (r % 100) >= chance {
            return (old, None);
        }
        s.icd = if tier >= 2 { ICD_5PC } else { ICD_3PC };
        (old, Some(r))
    });
    drop(old_state);

    let Some(seed) = roll_seed else {
        return;
    };

    // Compute scaled damage (fixed + attack/water bonus + Artillery Novice/Expert + 5pc boost)
    let base_dmg: u32 = if tier >= 2 { 45 } else { 35 };
    let bonus = attack_panel(h) / 25 + water_panel(h) / 4;
    let mut dmg = base_dmg + bonus;
    if unsafe { actor.has_skill(ARTILLERY_EXPERT) } {
        dmg = (dmg * 130 + 50) / 100;
    } else if unsafe { actor.has_skill(ARTILLERY_NOVICE) } {
        dmg = (dmg * 115 + 50) / 100;
    }
    if tier >= 2 {
        dmg = (dmg * 120 + 50) / 100;
    }
    let damage = dmg.clamp(1, 999) as u16;

    // Launch origin: near struck monster (fallback to hunter front)
    let h_pos = actor.character().position();
    let mut origin = h_pos;
    origin[1] += 110.;
    let mut target_pos = h_pos;
    if let Some(scene) = unsafe { HurtScene::from_raw(h) } {
        if let Some(mon) = scene
            .monsters()
            .find(|m| m.character().actor_address() == c.monster)
        {
            target_pos = mon.character().position();
            // Launch from midpoint biased toward monster so player immediately sees the arc pop out
            origin = [
                h_pos[0] * 0.35 + target_pos[0] * 0.65,
                target_pos[1].max(h_pos[1]) + 115.,
                h_pos[2] * 0.35 + target_pos[2] * 0.65,
            ];
        }
    }
    let floor = target_pos[1].min(h_pos[1]);
    let base_yaw = actor.target_yaw();
    let area = actor.area();
    let count: usize = if tier >= 2 { 2 } else { 1 };
    let flight_scale = if tier >= 2 { 0.50 } else { 0.45 };

    let mut spawned = Vec::with_capacity(count);
    for idx in 0..count {
        let jitter = (((seed >> (8 * idx)) & 0xff) as i32 - 128) * 18; // ~±12 deg
        let fan: i32 = if count == 2 {
            if idx == 0 { -5100 } else { 5100 } // ±28 deg symmetric fan
        } else {
            0
        };
        let yaw = base_yaw.wrapping_add((fan + jitter) as u16);
        let (sn, cs) = Angle::from_units(yaw).sin_cos();
        let horiz = 200. + (((seed >> (4 + idx * 7)) & 0x3f) as f32) * 2.0; // 200..326 cm/s
        let vy = 340. + (((seed >> (10 + idx * 5)) & 0x1f) as f32) * 2.5; // 340..418 cm/s
        let fx = spawn_flight(origin, yaw, flight_scale);
        spawned.push(GearCrystal {
            p: origin,
            v: [sn * horiz, vy, cs * horiz],
            floor,
            frames: 90., // 1.5s safety cap
            yaw,
            area,
            tier,
            damage,
            fx,
        });
    }

    let mut evicted = Vec::new();
    STATE.with(|slot| {
        if let Some(s) = slot.as_mut() {
            for c_item in spawned {
                if s.crystals.len() >= MAX_CRYSTALS {
                    evicted.push(s.crystals.remove(0));
                }
                s.crystals.push(c_item);
            }
        }
    });
    drop(evicted);
}

fn detonate_at(scene: &HurtScene<'_>, p: Pos, yaw: u16, tier: u8, damage: u16) {
    let burst_scale = if tier >= 2 { 0.60 } else { 0.50 };
    emit_burst(p, yaw, burst_scale);
    let radius = if tier >= 2 { 260.0 } else { 220.0 };
    let r2 = radius * radius;
    for mon in scene.monsters() {
        let mp = mon.character().position();
        let dx = mp[0] - p[0];
        let dz = mp[2] - p[2];
        let dy = mp[1] - p[1];
        // Horizontal radius + generous vertical envelope for monster torso/head
        if dx * dx + dz * dz <= r2 + 120. * 120. && dy.abs() <= 320. {
            // Credit hit to main body/part 0 (or closest valid part 0..8) cleanly with multiplayer sync
            let _ = mon.queue_part_hit(0, damage);
        }
    }
}

pub fn clear() {
    drop(STATE.with(Option::take));
}

fn update(a: Hunter<'_>) {
    let h = a.actor_address();
    let (tier, _) = set_info(h);
    if tier == 0 || !unsafe { a.is_alive() } {
        clear();
        return;
    }
    let Some(scene) = (unsafe { HurtScene::from_raw(h) }) else {
        return;
    };
    let dt = scene.frames().clamp(0., 3.);
    if dt <= 0. {
        return;
    }
    let step_sec = dt / 60.;
    let area = scene.area();
    let key = state_key(h);

    // Take crystal list out of lock so terrain/FX/hit calls never re-enter STATE!
    let mut active = STATE.with(|slot| {
        let s = slot.as_mut()?;
        if s.key != key {
            return None;
        }
        s.icd = (s.icd - dt).max(0.);
        Some(core::mem::take(&mut s.crystals))
    });

    let Some(mut list) = active.take() else {
        return;
    };
    let mut kept = Vec::with_capacity(list.len());
    for mut item in list.drain(..) {
        if item.area != area {
            drop(item.fx);
            continue;
        }
        let prev = item.p;
        item.p[0] += item.v[0] * step_sec;
        item.p[1] += item.v[1] * step_sec - 0.5 * GRAVITY * step_sec * step_sec;
        item.p[2] += item.v[2] * step_sec;
        item.v[1] -= GRAVITY * step_sec;
        item.frames -= dt;

        let wall = scene.terrain(prev, item.p);
        let hit_ground = wall.is_some() || item.p[1] <= item.floor || item.frames <= 0.;
        if hit_ground {
            let impact = wall.unwrap_or([item.p[0], item.p[1].max(item.floor), item.p[2]]);
            drop(item.fx);
            detonate_at(&scene, impact, item.yaw, item.tier, item.damage);
        } else {
            item.fx.move_pos(item.p);
            kept.push(item);
        }
    }

    let leftover = STATE.with(|slot| {
        if let Some(s) = slot.as_mut() {
            if s.key == key {
                s.crystals.extend(kept);
                return Vec::new();
            }
        }
        kept
    });
    drop(leftover);
}

// Chained scene-tick & clean hunt-exit FX unloader (`0x16abac`, same hook point as em049-mod)
#[forge::hook(offset = 0x16abac)]
unsafe fn after_expand(manager: u32) -> u32 {
    let result = original!(manager);
    let Some(h) = (unsafe { Hunter::local() }) else {
        clear();
        crystals::clear_all();
        icicles::clear_all();
        return result;
    };
    if manager == 0 || !h.is_quest() {
        clear();
        crystals::clear_all();
        icicles::clear_all();
        return result;
    }
    update(h);
    result
}

/// Chained GU hair-occlusion rule for Aoi Hermitaur helmets (972..=975).
/// Strictly follows `GU移植必看.md`:
/// - Reads live bound model `*(helm + 0x1380)` (NEVER `+0x137c`)
/// - Skips Prowler (`actor + 0x13cc & 8 != 0`)
/// - Respects "Hide Helm" (`actor + 0x2464 & 16 != 0`)
/// - Clears all 16 hair groups (`!0xffff`, including `m_hair013`)
#[inline]
unsafe fn apply_em151_hair_hide(actor: u32) {
    if actor == 0
        || (get::<u8>(actor + 5068) & 8) != 0
        || (get::<u32>(actor + 0x2464) & 16) != 0
    {
        return;
    }
    let helm = get::<u32>(actor + 9108);
    let hair = get::<u32>(actor + 9112);
    if helm == 0 || hair == 0 || get::<u32>(helm + 0xf0) == 0 {
        return;
    }
    let model = get::<u32>(helm + 0x1380);
    if !(HELM_MODEL_FIRST..=HELM_MODEL_LAST).contains(&model) {
        return;
    }
    let flags = hair + 272;
    unsafe { (flags as *mut u32).write_unaligned(get::<u32>(flags) & !0xffff) };
}

#[forge::hook(offset = 0x28715c)]
unsafe extern "C" fn hair_visibility(actor: u32) {
    unsafe { original!(actor) };
    unsafe { apply_em151_hair_hide(actor) };
}

unsafe extern "C" fn helmet(_: InstanceHandle, raw: *const PartUpdateContext) {
    let Some(c) = (unsafe { raw.as_ref() }) else {
        return;
    };
    if c.actor == 0 || c.part == 0 || c.target.sub_kind != 0 || get::<u32>(c.actor + 9108) != c.part
    {
        return;
    }
    unsafe { apply_em151_hair_hide(c.actor) };
}

static SET: TraitTemplate = {
    let mut t = TraitTemplate::new(c"em151:crystal", &[], instantiate);
    t.on_crit_roll = Some(strike);
    t
};

static HELM: EffectTemplate = {
    let mut t = EffectTemplate::new(c"em151:helm", &[], instantiate);
    t.on_part_update = Some(helmet);
    t
};

pub fn install_scene_cleanup() {
    let base = forge::mem::text_addr();
    let exp = (base + 0x16abac) as *const u32;
    let exp_ok = unsafe {
        let w0 = exp.read();
        (w0 >> 16) == 0xe92d || w0 == 0xe51ff004
    };
    if exp_ok {
        forge::install_hook!(base, after_expand);
    } else {
        forge::log::prelude::error!("em151 unsupported after_expand prologue");
    }
}

pub fn install() {
    let base = forge::mem::text_addr();
    // 1. Chained hair visibility hook (accepts both pristine prologue and chained `ldr pc, [pc, #-4]`)
    let vis = (base + HAIR_VIS_UPDATE) as *const u32;
    let vis_ok = unsafe {
        let w0 = vis.read();
        let w1 = vis.add(1).read();
        (w0 == 0xe92d41f0 && w1 == 0xe3a01004) || w0 == 0xe51ff004
    };
    if vis_ok {
        forge::install_hook!(base, hair_visibility);
    } else {
        forge::log::prelude::error!("em151 unsupported hair visibility prologue");
    }

    // 2. Chained frame-update & hunt-exit FX teardown hook (`0x16abac`)
    install_scene_cleanup();

    // 3. Register trait & helm effect templates with 0-mhgu-sdk
    let Some(mgr) = EquipmentManager::current() else {
        forge::log::prelude::error!("em151 missing equipment manager");
        return;
    };
    if mgr.traits().register_template(&SET).is_err() {
        forge::log::prelude::error!("em151 missing trait service");
    }
    if mgr.effects().register_template(&HELM).is_err() {
        forge::log::prelude::error!("em151 missing helm service");
    }
}
