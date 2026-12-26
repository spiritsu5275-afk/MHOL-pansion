//! G3 star and calamity flocks. Shared CAF flight, distinct hatch/kill and volley rules.
use crate::arbiter_flight::{self as flight, Order, Pos, distance};
use crate::port;
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    combat::collision::scene_frames,
    geometry::{Angle, Bearing},
    monster::{
        ActionDecision, ActionId, BehaviorEvent, MonsterDefinition, MonsterEntity, TransitionMode,
        ailments, behavior,
        context::{MonsterContext, MotionSegment},
        species,
    },
    particle::Anchor,
    sync::Shared,
};
const CLIP_FLY: u16 = 0;
const CLIP_SPRINT: u16 = 1;
const CLIP_ACCEL: u16 = 2;
const CLIP_BRAKE: u16 = 5;
const CLIP_FLINCH: u16 = 4;
const CLIP_HATCH: u16 = 6;
const CLIP_STRIKE_CIRCLE: u16 = 12;

const CLIP_IDLE: u16 = CLIP_FLY;
const MAX_ARBITER_FLIES: usize = 5;
const EMC_COMBAT_STATE: u8 = 1;

// Combat action slots (group 3) matching em113_01.emc
const ACT_OPENING: u8 = 128;
const ACT_RECOVER: u8 = 129;
const ACT_ORBIT: u8 = 130;
const ACT_DIVE: u8 = 131;
const ACT_HOMING_BOMB: u8 = 132;
const ACT_HATCH: u8 = 133; // Item 11: Plays CLIP_HATCH (m028_start.caf) when hatched from a feather
const ACT_HARASS: u8 = 134; // Item 1: Low-damage zero-knockback chip harass on boss low roar (150)
const ACT_DISPATCH: u8 = 146;

const FLY_HDE_DETONATE: u16 = 2;
const FLY_HDE_HARASS: u16 = 3;

/// Player-inflicted Starlight Butterfly kills (excludes self-detonation and temp-hatch expiry).
/// Drained by Estrellian's Stage 3 rage tracker (Item 12: 3 kills -> immediate Rage!).
static PLAYER_KILLS: AtomicU32 = AtomicU32::new(0);

pub fn take_player_kills() -> u32 {
    PLAYER_KILLS.swap(0, Ordering::AcqRel)
}

// GU 1.4 native sEnemy singleton, addBoss (`0x05d628`), and removeBoss (`0x05d4fc`)
const SENEMY_PTR_OFFSET: u32 = 0x1851fe0;
const ADD_BOSS_OFFSET: u32 = 0x05d628;
const REMOVE_BOSS_OFFSET: u32 = 0x05d4fc;
const G3_RANKS: [u8; 3] = [71, 92, 86]; // Matches questData gore[105..108]
pub const MAX_BUTTERFLIES: usize = 5; // Item 3: global maximum concurrent Starlight Butterflies = 5
const TEMP_HATCH_LIFE: f32 = 1260.0; // 21s natural lifetime for Stage-2 blade-hatched temp butterflies

/// Deferred safe removal queue: (actor_addr, countdown_frames) per sEnemy slot 0..10.
/// Drained outside the dead butterfly's own `fly_tick` so GU's `sEnemy::removeBoss` (`0x05d4fc`)
/// cleanly destroys the unit (`vtable[0x40]`), leaves ZERO corpse residue, and frees the slot!
static PENDING_REMOVE: Shared<[(u32, u8); 10]> = Shared::new([(0, 0); 10]);

#[repr(C)]
struct SpawnInfo {
    flag0: u8,
    area: u8,
    flag2: u8,
    flag3: u8,
    flag4: u8,
    flag5: u8,
    pad: [u8; 2],
    pos: [f32; 3],
    rot: [u32; 3],
}

#[derive(Clone, Copy)]
struct BossSnapshot {
    area: u8,
    pos: [f32; 3],
    stage: u8,
    alive: bool,

    phase: f32,
    anchors: [Pos; 5],
    drift: [Pos; 5],
    gather_active: bool,
}
const EMPTY_BOSS: BossSnapshot = BossSnapshot {
    area: 0,
    pos: [0.; 3],
    stage: 0,
    alive: false,
    phase: 0.,
    anchors: [[0.; 3]; 5],
    drift: [[0.; 3]; 5],
    gather_active: false,
};
static BOSS_STATE: Shared<BossSnapshot> = Shared::new(EMPTY_BOSS);
pub fn reset_flock() {
    BOSS_STATE.with(|b| *b = EMPTY_BOSS);
    FLY_ACTORS.with(|a| *a = [None; 10]);
    PENDING_REMOVE.with(|q| *q = [(0, 0); 10]);
    PLAYER_KILLS.store(0, Ordering::Release);
}
/// Item 3: Global maximum live Starlight Butterflies = 5 across all stages.
#[allow(dead_code)]
pub const fn max_for_stage(_stage: u8) -> usize {
    MAX_BUTTERFLIES
}
fn path_point(path: &[[[i16; 3]; 5]], frame: f32, mount: usize) -> Pos {
    let f = frame.clamp(0., (path.len() - 1) as f32);
    let i = f as usize;
    let a = path[i][mount];
    let b = path[(i + 1).min(path.len() - 1)][mount];
    core::array::from_fn(|axis| a[axis] as f32 + (b[axis] - a[axis]) as f32 * (f - i as f32))
}

#[inline(never)]

pub fn sync_boss_state(ctx: &MonsterContext<'_>, formation: u16, alive: bool, stage: u8) {
    use crate::flight_paths::{ASSEMBLE, FORMATION, GUARD};
    let pos = ctx.character().position();
    let dt = scene_frames().clamp(0., 3.);
    let sample = ctx.character().motion_sample();
    let area = ctx.character().area();
    let (phase, previous, previous_pos) = BOSS_STATE.with(|b| {
        (
            b.phase,
            if b.area == area {
                b.anchors
            } else {
                [[0.; 3]; 5]
            },
            b.pos,
        )
    });
    let phase = if alive && area != 0 {
        (phase + dt * 0.5) % (GUARD.len() - 1) as f32
    } else {
        0.
    };
    let continuous = distance(previous_pos, pos) < 1500.;
    let anchors = core::array::from_fn(|i| {
        if !alive {
            return pos;
        }
        let mut local = path_point(GUARD, phase, i);
        if sample.is_finite() && sample >= 0. {
            let special = match formation {
                24 => Some((FORMATION, sample * 180. / 226., 226.)),
                11 => Some((ASSEMBLE, sample * 0.5, 410.)),
                _ => None,
            };
            if let Some((path, frame, end)) = special {
                let point = path_point(path, frame, i);
                let weight = (sample.min(end - sample) / 30.).clamp(0., 1.);
                let weight = weight * weight * (3. - 2. * weight);
                for k in 0..3 {
                    local[k] += (point[k] - local[k]) * weight;
                }
            }
        }
        // OL Z is GU Y. Keep the CAF heights, including the dives. Only
        // raise the low end to keep BD00 clear of the terrain.
        for v in &mut local {
            *v *= 70. / 77.;
        }
        local[1] = local[1].max(110.);
        let goal = ctx.world_offset(local);
        // Suppress single-frame jumps during a boss pivot or transition.
        if previous[i] != [0.; 3] && continuous {
            flight::approach(previous[i], goal, dt * 46.)
        } else {
            goal
        }
    });
    let drift = core::array::from_fn(|i| {
        if previous[i] == [0.; 3] || dt <= 0. || !continuous {
            return [0.; 3];
        }
        core::array::from_fn(|k| (anchors[i][k] - previous[i][k]) / dt)
    });

    BOSS_STATE.with(|b| {
        *b = BossSnapshot {
            area,
            stage,
            alive,
            phase,
            pos,
            anchors,
            drift,
            gather_active: false,
        }
    });
}
include!("m028_flight.rs");
/// Safely remove dead butterflies from `sEnemy` & `cUnit` via GU's native `sEnemy::removeBoss` (`0x05d4fc`).
/// Called every frame from Estrellian's tick (never inside the dead butterfly's own tick).
pub fn drain_pending_removals() {
    let base = forge::mem::text_addr();
    let roster = unsafe { *((base + SENEMY_PTR_OFFSET) as *const u32) };
    if roster == 0 {
        return;
    }
    let mut ready = [0u32; 10];
    let mut n = 0usize;
    PENDING_REMOVE.with(|q| {
        for slot in 0..10usize {
            let (actor, wait) = q[slot];
            if actor == 0 {
                continue;
            }
            if wait > 1 {
                q[slot].1 = wait - 1;
            } else {
                q[slot] = (0, 0);
                let live = unsafe { *((roster + 28 + (slot as u32) * 4) as *const u32) };
                if live == actor {
                    ready[n] = actor;
                    n += 1;
                }
            }
        }
    });
    if n == 0 {
        return;
    }
    type RemoveBossFn = unsafe extern "C" fn(u32, u32);
    let remove_boss: RemoveBossFn = unsafe { core::mem::transmute(base + REMOVE_BOSS_OFFSET) };
    for &actor in &ready[..n] {
        FLY_ACTORS.with(|actors| {
            for entry in actors.iter_mut() {
                if entry.is_some_and(|st| st.actor == actor) {
                    *entry = None;
                }
            }
        });
        unsafe {
            remove_boss(roster, actor);
        }
    }
}

/// Count live `em113_01` butterflies directly from GU's `sEnemy` large-monster roster (slots 0..10).
pub fn alive_count() -> usize {
    let base = forge::mem::text_addr();
    let roster = unsafe { *((base + SENEMY_PTR_OFFSET) as *const u32) };
    if roster == 0 {
        return 0;
    }
    let mut count = 0usize;
    for slot in 0..10usize {
        let actor = unsafe { *((roster + 28 + (slot as u32) * 4) as *const u32) };
        if actor == 0 {
            continue;
        }
        if PENDING_REMOVE.with(|q| q[slot].0 == actor) {
            continue;
        }
        let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
            continue;
        };
        if port::fly(ctx.kind())
            && ctx.health().0 > 0
            && ctx.current_action().group != 11
            && !FLY_ACTORS
                .with(|a| a[slot].is_some_and(|st| st.actor == actor && st.self_terminated))
        {
            count += 1;
        }
    }
    count
}

fn free_roster_slots() -> usize {
    let base = forge::mem::text_addr();
    let roster = unsafe { *((base + SENEMY_PTR_OFFSET) as *const u32) };
    if roster == 0 {
        return 0;
    }
    let mut free = 0usize;
    for slot in 1..10usize {
        let actor = unsafe { *((roster + 28 + (slot as u32) * 4) as *const u32) };
        if actor == 0 {
            free += 1;
        }
    }
    free
}

#[allow(dead_code)]
pub fn needs_replenish(stage: u8) -> bool {
    alive_count() < max_for_stage(stage) && free_roster_slots() > 0
}

/// Internal helper: spawn one real `em113_01` at a specific world position and yaw.
fn spawn_butterfly_at(
    boss_ctx: &MonsterContext<'_>,
    mut spawn_pos: [f32; 3],
    yaw: u16,
    temporary: bool,
) -> bool {
    if (boss_ctx.kind() == port::CAL_SPECIES && alive_count() >= 4)
        || !boss_ctx.locally_owned()
        || boss_ctx.health().0 == 0
        || free_roster_slots() == 0
    {
        return false;
    }
    let base = forge::mem::text_addr();
    let roster = unsafe { *((base + SENEMY_PTR_OFFSET) as *const u32) };
    if roster == 0 {
        return false;
    }
    let boss_pos = boss_ctx.character().position();
    if let Some(floor) = boss_ctx.character().floor_at(spawn_pos) {
        if libm::fabsf(floor - boss_pos[1]) <= 220.0 {
            spawn_pos[1] = floor;
        }
    } else {
        spawn_pos[1] = boss_pos[1];
    }

    let info = SpawnInfo {
        flag0: 0,
        area: boss_ctx.character().area(),
        flag2: 0,
        flag3: 0,
        flag4: 0,
        flag5: 0,
        pad: [0, 0],
        pos: spawn_pos,
        rot: [0, u32::from(yaw), 0],
    };

    type AddBossFn = unsafe extern "C" fn(u32, u32, *const SpawnInfo, u32, u32) -> u32;
    let add_boss: AddBossFn = unsafe { core::mem::transmute(base + ADD_BOSS_OFFSET) };
    let actor = unsafe {
        add_boss(
            roster,
            u32::from(
                if boss_ctx.kind() == port::CAL_SPECIES {
                    port::CAL_FLY_SPECIES
                } else {
                    port::BUTTERFLY_SPECIES
                }
                .get(),
            ),
            &info as *const SpawnInfo,
            0xffff,
            0,
        )
    };
    if actor == 0 {
        forge::log::prelude::warn!("estrellian: add_boss returned null for em113_01");
        return false;
    }

    // Mirror GU quest-start spawn (`0x3a9f84`): immediate active spawn (status[0x1a5]=0, actor[0x7426]=0)!
    // NOTE: Setting actor[0x7426]=1 / status[0x1a5]=5 (from arena wave spawner 0x068208) put summoned
    // butterflies into hidden standby (0x0ad998 -> 0xbd4a8 status[0x5ac]=1) and skipped local activation!
    unsafe {
        let status = *((actor + 0x1428) as *const u32);
        if status != 0 {
            *((status + 0x5cb8) as *mut u8) = 0xff;
            *((status + 0x39c) as *mut u8) = G3_RANKS[0];
            *((status + 0x39d) as *mut u8) = G3_RANKS[1];
            *((status + 0x39e) as *mut u8) = G3_RANKS[2];
            *((status + 0x1b0) as *mut f32) = 1.0;
            *((status + 0x1a5) as *mut u8) = 0;
            *((status + 0x1a6) as *mut u8) = 0;
        }
        *((actor + 0xb722) as *mut u16) = 0;
        *((actor + 0x7426) as *mut u8) = 0;
    }

    // Tag newly spawned slot with temporary lifetime + real m028_start.caf hatch clip if hatched from feather
    if let Some(ctx) = unsafe { MonsterContext::from_raw(actor) } {
        if let Some(slot) = ctx.roster_slot() {
            if slot < 10 {
                PENDING_REMOVE.with(|q| q[slot] = (0, 0));
                FLY_ACTORS.with(|actors| {
                    let mut st = FlyState::new(&ctx, actor, slot, actors);
                    st.temp_life = if temporary { TEMP_HATCH_LIFE } else { 0.0 };
                    st.pending_hatch = temporary;
                    st.opening_done = temporary;
                    actors[slot] = Some(st);
                });
                forge::log::prelude::info!(
                    "estrellian: summoned em113_01 slot={slot} actor=0x{actor:x} temp={temporary}"
                );
            }
        }
    }

    if boss_ctx.in_active_area() {
        let fx_pos = [spawn_pos[0], spawn_pos[1] + 105.0, spawn_pos[2]];
        emit_fx(port::FX_RING, spawn_pos, yaw);
        emit_fx(port::FX_LIFT, fx_pos, yaw);
        emit_fx(port::FX_MOTES, fx_pos, yaw);
    }
    true
}

/// Summon EXACTLY ONE live `em113_01` beside Estrellian if `alive_count() < cap` (hard max 5).
pub fn summon_one_up_to(boss_ctx: &MonsterContext<'_>, cap: usize) -> bool {
    let cap = cap.min(MAX_BUTTERFLIES);
    let current = alive_count();
    if current >= cap {
        return false;
    }
    let boss_pos = boss_ctx.character().position();
    let side = if current % 2 == 0 { 1.0 } else { -1.0 };
    let z_off = 180.0 + ((current % 3) as f32) * 55.0;
    let mut spawn_pos = boss_ctx.world_offset([220.0 * side, 0.0, z_off]);
    let probe_from = [boss_pos[0], boss_pos[1] + 90.0, boss_pos[2]];
    let probe_to = [spawn_pos[0], boss_pos[1] + 90.0, spawn_pos[2]];
    if boss_ctx.terrain_blocks_path(probe_from, probe_to) == Some(true) {
        spawn_pos = boss_ctx.world_offset([-180.0 * side, 0.0, 140.0]);
        let probe_alt = [spawn_pos[0], boss_pos[1] + 90.0, spawn_pos[2]];
        if boss_ctx.terrain_blocks_path(probe_from, probe_alt) == Some(true) {
            spawn_pos = boss_pos;
        }
    }
    spawn_butterfly_at(boss_ctx, spawn_pos, boss_ctx.yaw(), false)
}

/// Convenience: replenish ONE butterfly up to global max cap (5).
#[allow(dead_code)]
pub fn summon_one(boss_ctx: &MonsterContext<'_>, stage: u8) -> bool {
    summon_one_up_to(boss_ctx, max_for_stage(stage))
}

/// Stage 2 authentic MHOL blade hatching: when a landed Stage-2 crystal blade expires after 3s,
/// hatch ONE real temporary `em113_01` butterfly right at the blade's world position (capped at 5 total).
pub fn hatch_from_blade(boss_ctx: &MonsterContext<'_>, pos: [f32; 3], yaw: u16) -> bool {
    if alive_count() >= MAX_BUTTERFLIES {
        return false;
    }
    spawn_butterfly_at(boss_ctx, pos, yaw, true)
}

#[derive(Clone, Copy)]
struct FlyState {
    actor: u32,
    spawn: crate::MonsterSpawn,
    landed: f32,
    opened: bool,
    opening_done: bool,
    pending_hatch: bool,
    engaged_area: Option<u8>,
    temp_life: f32,
    death_started: bool,
    death_finished: bool,
    self_terminated: bool,
    rng: u32,
    mount: usize,
    pursuing: bool,
    velocity: Pos,
    altitude: Option<f32>,
    floor_sample: Option<FloorSample>,
    transition: f32,
    clip: u16,
    gather_angle: f32,
    age: f32,
    order: Option<Order>,
    destination: Option<Pos>,
    kind: u8,
    burst: flight::Burst,
    trail: f32,
}
impl FlyState {
    fn new(ctx: &MonsterContext<'_>, actor: u32, slot: usize, actors: &[Option<Self>; 10]) -> Self {
        let mount = (0..5)
            .find(|&m| {
                !actors.iter().enumerate().any(|(i, s)| {
                    i != slot
                        && s.is_some_and(|o| o.actor != actor && !o.death_started && o.mount == m)
                })
            })
            .unwrap_or(slot % 5);
        Self {
            actor,
            spawn: ctx.spawn(),
            landed: 0.,
            opened: false,
            mount,
            opening_done: false,
            pending_hatch: false,
            engaged_area: None,
            temp_life: 0.,
            death_started: false,
            death_finished: false,
            self_terminated: false,
            pursuing: true,
            velocity: [0.; 3],
            altitude: None,
            floor_sample: None,
            transition: 0.,
            clip: u16::MAX,
            gather_angle: 0.,
            age: 0.,
            order: None,
            destination: None,
            kind: 0,
            burst: Default::default(),
            trail: 0.,
            rng: actor ^ ((slot as u32).wrapping_mul(0x9e37_79b9)) ^ 0x51a7_b3ef,
        }
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng;
        if x == 0 {
            x = 0x9e37_79b9;
        }
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }
}

static FLY_ACTORS: Shared<[Option<FlyState>; 10]> = Shared::new([None; 10]);
fn with_fly<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut FlyState) -> R) -> Option<R> {
    let slot = ctx.roster_slot()?;
    with_slot(ctx, slot, f)
}

// Slot is valid only within this callback. Still verify the spawn revision
// on every borrowed state. Do not keep a roster index across frames.
fn with_slot<R>(
    ctx: &MonsterContext<'_>,
    slot: usize,
    f: impl FnOnce(&mut FlyState) -> R,
) -> Option<R> {
    if slot >= 10 {
        return None;
    }
    let addr = ctx.actor_address();
    FLY_ACTORS.with(|actors| {
        if actors[slot].is_none_or(|s| s.actor != addr || s.spawn != ctx.spawn()) {
            actors[slot] = Some(FlyState::new(ctx, addr, slot, actors));
        }
        actors[slot].as_mut().map(f)
    })
}

static BUTTERFLY_SPECIES_DEF: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(false),
    on_create: Some(fly_created),
    ..species::SpeciesDefinition::custom(
        port::BUTTERFLY_SPECIES,
        port::BUTTERFLY_RESOURCES,
        species::SpeciesName::Localized([
            Some(c"星羽蝶"),
            Some(c"Starlight Butterfly"),
            Some(c"Papillon Stellaire"),
            Some(c"Sternenlicht-Falter"),
            Some(c"Farfalla Stellare"),
            Some(c"Mariposa Estelar"),
            Some(c"성우접"),
            Some(c"星羽蝶"),
            Some(c"星羽蝶"),
        ]),
        species::SpeciesIcon::Texture {
            code: port::BUTTERFLY_ICON_CODE as u32,
            path: c"GUI\\mhol\\species\\em113_01",
        },
    )
};

static BUTTERFLY_HOOKS: behavior::BehaviorHooks = behavior::BehaviorHooks {
    on_spawn: Some(fly_spawned),
    on_action_request: Some(fly_choose_action),
    on_action_tick: Some(fly_tick),
    on_event: Some(fly_event),
    ..behavior::BehaviorHooks::EMPTY
};

static BUTTERFLY_AILMENTS: ailments::AilmentRules = ailments::AilmentRules {
    buildup: None,
    base_thresholds: false,
    allow_ground_hold: true,
    allow_capture: false,
    first_poison_tick: 0,
    hold_poison_threshold: false,
    on_reaction_enter: None,
};

static CAL_FLY_SPECIES_DEF: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(false),
    on_create: Some(fly_created),
    ..species::SpeciesDefinition::custom(
        port::CAL_FLY_SPECIES,
        port::CAL_FLY_RESOURCES,
        species::SpeciesName::Localized([
            Some(c"禍星羽蝶"),
            Some(c"Doom Butterfly"),
            Some(c"Papillon Stellaire"),
            Some(c"Sternenlicht-Falter"),
            Some(c"Farfalla Stellare"),
            Some(c"Mariposa Estelar"),
            Some(c"성우접"),
            Some(c"禍星羽蝶"),
            Some(c"祸星羽蝶"),
        ]),
        species::SpeciesIcon::Texture {
            code: port::CAL_FLY_ICON_CODE as u32,
            path: c"GUI\\mhol\\species\\em113_05",
        },
    )
};

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[
        MonsterEntity {
            hooks: Some(&BUTTERFLY_HOOKS),
            directions: Some(&port::BUTTERFLY_ATTACK_DIRECTIONS),
            ailments: Some(&BUTTERFLY_AILMENTS),
            ..MonsterEntity::new(&CAL_FLY_SPECIES_DEF)
        },
        MonsterEntity {
            hooks: Some(&BUTTERFLY_HOOKS),
            directions: Some(&port::BUTTERFLY_ATTACK_DIRECTIONS),
            ailments: Some(&BUTTERFLY_AILMENTS),
            ..MonsterEntity::new(&BUTTERFLY_SPECIES_DEF)
        },
    ],
    ..MonsterDefinition::DEFAULT
};

pub fn register() {
    if let Err(err) = mhfz_sdk::monster::register_port(&DEFINITION) {
        forge::log::prelude::error!("estrellian butterfly species register failed: {err:?}");
    }
}

fn emit_fx(route: usize, pos: [f32; 3], yaw: u16) {
    unsafe {
        port::effects().emit(route, Anchor::World(pos, yaw));
    }
}

extern "C" fn fly_created(ctx: &mut MonsterContext<'_>) {
    port::select(ctx.kind());
    unsafe {
        port::effects().preload();
    }
    FLY_ACTORS.with(|actors| {
        for s in actors {
            if s.is_some_and(|st| st.actor == ctx.actor_address()) {
                *s = None;
            }
        }
    });
}

unsafe extern "C" fn fly_spawned(ctx: &mut MonsterContext<'_>) {
    ctx.set_draw_group_visible(0, true);
    with_fly(ctx, |st| {
        if !st.pending_hatch {
            st.opening_done = false;
        }
        st.engaged_area = None;
        st.death_started = false;
        st.death_finished = false;
    });
    if ctx.in_active_area() {
        let mut p = ctx.character().position();
        p[1] += 105.0;
        emit_fx(port::FX_LIFT, p, ctx.yaw());
        emit_fx(port::FX_MOTES, p, ctx.yaw());
    }
}

unsafe extern "C" fn fly_event(_ctx: &mut MonsterContext<'_>, _event: BehaviorEvent) {}

fn refresh_engagement(ctx: &mut MonsterContext<'_>) {
    if !ctx.locally_owned() {
        return;
    }
    let area = ctx.character().area();
    let hunters = ctx.hunters_in_area();
    let Some((slot, _)) = hunters
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.map(|pos| (i, pos)))
        .next()
    else {
        return;
    };
    let detected = ctx.detected_hunters();
    if ctx.primary_target_position().is_none() {
        ctx.track_hunter(slot as u8);
        if detected == 0 && with_fly(ctx, |s| s.engaged_area != Some(area)) == Some(true) {
            ctx.engage_hunter(slot as u8);
        }
    }
    if detected != 0 || ctx.detected_hunters() != 0 {
        with_fly(ctx, |s| s.engaged_area = Some(area));
    }
}

unsafe extern "C" fn fly_choose_action(
    ctx: &mut MonsterContext<'_>,
    requested: ActionId,
    mode: TransitionMode,
) -> ActionDecision {
    if !ctx.locally_owned() || ctx.health().0 == 0 {
        return ActionDecision::Native;
    }
    if requested == ActionId::new(3, ACT_OPENING) && with_fly(ctx, |s| s.opening_done) == Some(true)
    {
        return ActionDecision::Replace {
            action: ActionId::new(3, ACT_RECOVER),
            mode,
        };
    }
    if requested != ActionId::new(3, ACT_DISPATCH) {
        return ActionDecision::Native;
    }

    ActionDecision::Replace {
        action: ActionId::new(3, ACT_ORBIT),
        mode,
    }
}
fn run_single_clip(ctx: &mut MonsterContext<'_>, clip: u16, speed: f32, resume_combat: bool) {
    let seg = [MotionSegment {
        clip,
        markers: &[],
        transition: MotionSegment::ON_END,
    }];
    let mut completed = false;
    ctx.tick_motion_sequence_with(
        0,
        &seg,
        |_, _| 5.0,
        |_, _, _, _| {},
        |ctx| {
            completed = true;
            if ctx.locally_owned() {
                if resume_combat {
                    ctx.resume_emc_at_state(EMC_COMBAT_STATE);
                } else {
                    ctx.resume_emc();
                }
            }
        },
    );
    if !completed {
        ctx.set_motion_speed(speed);
    }
}

fn tick_slain(ctx: &mut MonsterContext<'_>) {
    let (first, player_kill) = with_fly(ctx, |st| {
        let f = !st.death_started;
        st.death_started = true;
        st.death_finished = true;
        (f, f && !st.self_terminated)
    })
    .unwrap_or((false, false));

    // Item 12: Count genuine player-inflicted kills (NOT homing detonation or temp expiry) toward Stage 3 Rage!
    if player_kill && ctx.locally_owned() {
        PLAYER_KILLS.fetch_add(1, Ordering::AcqRel);
    }

    // On death, burst cleanly into scattering starlight VFX and leave ZERO corpse model!
    ctx.close_attacks();
    ctx.set_draw_group_visible(0, false);
    unsafe {
        let flags = (ctx.actor_address() as *mut u8).add(0x1404).cast::<u32>();
        flags.write_unaligned(flags.read_unaligned() | 6);
    }

    if first {
        if ctx.in_active_area() {
            let mut p = ctx.character().position();
            let yaw = ctx.yaw();
            emit_fx(port::FX_RING, p, yaw);
            p[1] += 105.0;
            emit_fx(port::FX_RETURN, p, yaw);
            emit_fx(port::FX_MOTES, p, yaw);
            emit_fx(port::FX_WAKE, p, yaw);
            port::SOUND.play_monster_at(ctx, port::SE_BODY_WHOOSH, p);
        }
        if let Some(slot) = ctx.roster_slot() {
            if slot < 10 {
                let actor = ctx.actor_address();
                PENDING_REMOVE.with(|q| q[slot] = (actor, 4));
            }
        }
    }
    ctx.finish_slain_motion();
}

fn kill_self_now(ctx: &mut MonsterContext<'_>) {
    unsafe {
        let status = *((ctx.actor_address() + 0x1428) as *const u32);
        if status != 0 {
            *((status + 880) as *mut i32) = 0;
        }
    }
    ctx.request_action(ActionId::new(11, 0), TransitionMode::Interrupt);
}

fn flight_effects(ctx: &MonsterContext<'_>, clip: u16, start: bool, dt: f32) {
    if !ctx.in_active_area() {
        return;
    }
    let fast = matches!(clip, CLIP_ACCEL | CLIP_SPRINT | CLIP_STRIKE_CIRCLE);
    let due = with_fly(ctx, |s| {
        s.trail -= dt;
        if s.trail > 0. && !start {
            return false;
        }
        s.trail = if fast { 10. } else { 28. };
        true
    })
    .unwrap_or(false);
    if due {
        let mut p = flight_position(ctx);
        p[1] += 105.;
        emit_fx(
            if fast { port::FX_TRAIL } else { port::FX_MOTES },
            p,
            ctx.yaw(),
        );
        if start && matches!(clip, 9..=11) {
            emit_fx(port::FX_LIFT, p, ctx.yaw());
        }
    }
}
// Eligibility and assignment share the exact same roster and busy checks.
fn visit_idle(
    boss: &MonsterContext<'_>,
    mut visit: impl FnMut(usize, &mut FlyState) -> bool,
) -> usize {
    let species = if boss.kind() == port::CAL_SPECIES {
        port::CAL_FLY_SPECIES
    } else {
        port::BUTTERFLY_SPECIES
    };
    let area = boss.character().area();
    if !BOSS_STATE.with(|b| b.alive && !b.gather_active) {
        return 0;
    }
    let base = forge::mem::text_addr();
    let roster = unsafe { *((base + SENEMY_PTR_OFFSET) as *const u32) };
    if roster == 0 {
        return 0;
    }
    let mut n = 0;
    for slot in 0..10 {
        let actor = unsafe { *((roster + 28 + (slot as u32) * 4) as *const u32) };
        if actor == 0 || PENDING_REMOVE.with(|q| q[slot].0 == actor) {
            continue;
        }
        let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
            continue;
        };
        if ctx.kind() != species
            || ctx.character().area() != area
            || ctx.health().0 == 0
            || !ctx.locally_owned()
            || ctx.current_action() != ActionId::new(3, ACT_ORBIT)
        {
            continue;
        }
        let sent = with_fly(&ctx, |st| {
            if st.pending_hatch || st.death_started || st.self_terminated || st.order.is_some() {
                return false;
            }
            visit(n, st)
        });
        if sent == Some(true) {
            n += 1;
        }
    }
    n
}

#[inline(never)]
pub fn besiege_ready(ctx: &MonsterContext<'_>) -> bool {
    visit_idle(ctx, |_, _| true) >= 2
}

#[inline(never)]
pub fn command(ctx: &MonsterContext<'_>, count: usize, explode: bool, harass: bool) {
    if !ctx.locally_owned() {
        return;
    }
    let targets = flight::targets(
        ctx.character().position(),
        ctx.hunters_in_area(),
        ctx.primary_hunter(),
    );
    let n = targets.iter().flatten().count();
    if n == 0 {
        return;
    }
    let kind = if explode {
        ACT_HOMING_BOMB
    } else if harass {
        ACT_HARASS
    } else {
        ACT_DIVE
    };
    // A hunter can kill or interrupt a butterfly during the roar.
    if explode && ctx.kind() == port::CAL_SPECIES && !besiege_ready(ctx) {
        return;
    }
    let cap = if explode { n.max(2) } else { count };
    let order = |i: usize, s: &mut FlyState| {
        if i >= cap {
            None
        } else {
            Some(Order::Hunter(
                targets[i % n]?,
                flight::strike_clip(s.next_u32()),
            ))
        }
    };
    visit_idle(ctx, |n, st| {
        let Some(next) = order(n, st) else {
            return false;
        };
        st.order = Some(next);
        st.kind = kind;
        st.opened = false;
        st.landed = 0.;
        // Stagger the locks on a shared target. Never move a locked
        // destination to chase a hunter who has already dodged.
        st.age = if matches!(next, Order::Hunter(..)) {
            -12. * n as f32
        } else {
            0.
        };
        st.destination = None;
        true
    });
}

fn strike_impact(ctx: &mut MonsterContext<'_>) {
    let kind = with_fly(ctx, |s| s.kind).unwrap_or(0);
    if kind == ACT_HOMING_BOMB {
        with_fly(ctx, |s| {
            s.self_terminated = true;
            s.order = None;
            s.burst = Default::default()
        });
    } else {
        let mut p = flight_position(ctx);
        p[1] += 65.;
        if ctx.in_active_area() {
            emit_fx(port::FX_DIVE, p, ctx.yaw());
        }
        let near = with_fly(ctx, |s| s.destination)
            .flatten()
            .is_some_and(|goal| distance(flight_position(ctx), goal) < 150.);
        if near {
            start_contact(ctx, kind);
            with_fly(ctx, |s| s.landed = 4.);
        } else {
            enter_flight_orbit(ctx);
        }
    }
}
fn start_contact(ctx: &mut MonsterContext<'_>, kind: u8) {
    if with_fly(ctx, |s| core::mem::replace(&mut s.opened, true)) == Some(false) {
        ctx.open_attack(if kind == ACT_HARASS {
            FLY_HDE_HARASS
        } else {
            1
        });
    }
}
fn reset_order(s: &mut FlyState) {
    s.opened = false;
    s.landed = 0.;
    s.kind = 0;
    s.order = None;
    s.destination = None;
    s.age = 0.;
    s.velocity = [0.; 3];
    s.pursuing = true;
    s.floor_sample = None;
}
fn expire(ctx: &mut MonsterContext<'_>) {
    with_fly(ctx, |s| s.self_terminated = true);
    kill_self_now(ctx);
    tick_slain(ctx);
}
unsafe extern "C" fn fly_tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    port::select(ctx.kind());
    if action.group == 11 || ctx.health().0 == 0 {
        tick_slain(ctx);
        return;
    }
    let boss = BOSS_STATE.with(|b| *b);
    let dt = scene_frames().clamp(0., 3.);
    let local = ctx.locally_owned();
    let Some(slot) = ctx.roster_slot() else {
        return;
    };
    if !local {
        with_fly(ctx, |s| {
            reset_order(s);
            s.altitude = None;
        });
        let clip = match (action.group, action.slot) {
            (10, _) => CLIP_FLINCH,
            (3, ACT_HATCH) => CLIP_HATCH,
            (3, ACT_HOMING_BOMB | ACT_DIVE | ACT_HARASS) => CLIP_STRIKE_CIRCLE,
            _ => CLIP_FLY,
        };
        animate(ctx, clip, 1.);
        return;
    }
    if !boss.alive {
        expire(ctx);
        return;
    }
    if with_fly(ctx, |s| s.self_terminated) == Some(true) {
        ctx.set_draw_group_visible(0, false);
        ctx.close_attacks();
        if let Some((show, hit, end)) = with_fly(ctx, |s| s.burst.tick(dt)) {
            let mut p = flight_position(ctx);
            p[1] += 55.;
            if show && ctx.in_active_area() {
                emit_fx(port::FX_BLADE_HIT, p, ctx.yaw());
                emit_fx(port::FX_DIVE, p, ctx.yaw());
                port::SOUND.play_monster_at(ctx, port::SE_BODY_WHOOSH, p);
            }
            if let Some(t) = hit {
                ctx.world_attack_at(FLY_HDE_DETONATE, p, 1., 0., t);
            }
            if end {
                expire(ctx);
            }
        }
        return;
    }
    if boss.area != 0 && ctx.character().area() != boss.area {
        let p = with_fly(ctx, |s| {
            reset_order(s);
            s.engaged_area = None;
            let mut p = boss.anchors[s.mount];
            p[1] -= 105.;
            p
        })
        .unwrap_or(boss.pos);
        unsafe {
            *((ctx.actor_address() + 0x1054) as *mut u8) = boss.area;
        }
        commit_flight(ctx, p);
        enter_flight_orbit(ctx);
        return;
    }
    refresh_engagement(ctx);
    if with_fly(ctx, |s| {
        if s.temp_life > 0. {
            s.temp_life -= dt;
            s.temp_life <= 0.
        } else {
            boss.stage == 1
        }
    }) == Some(true)
    {
        expire(ctx);
        return;
    }
    // Native flinch / stagger / ailment reactions (group 10)
    if action.group == 10 {
        with_fly(ctx, reset_order);
        if ctx.entering_action() {
            ctx.close_attacks();

            if ctx.in_active_area() {
                let mut p = ctx.character().position();
                p[1] += 105.0;
                emit_fx(port::FX_RETURN, p, ctx.yaw());
            }
        }
        let timed_cc = matches!(action.slot, 24 | 25 | 29 | 30);
        if timed_cc {
            let rem = ctx.ailment_frames();
            if rem > 0.0 {
                ctx.set_ailment_frames((rem - dt).max(0.0));
                let seg = [MotionSegment {
                    clip: CLIP_IDLE,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                }];
                ctx.tick_motion_sequence_with(
                    0,
                    &seg,
                    |_, _| 4.0,
                    |_, _, _, _| {},
                    |ctx| ctx.restart_motion_sequence(),
                );
                return;
            }
            ctx.finish_timed_ailment();
            if ctx.locally_owned() {
                ctx.resume_emc_at_state(EMC_COMBAT_STATE);
            }
            return;
        }
        run_single_clip(ctx, CLIP_FLINCH, 1.0, true);
        return;
    }

    // The owner starts following immediately, even before the first hunter arrives.
    if with_fly(ctx, |s| s.pending_hatch) == Some(true) && action != ActionId::new(3, ACT_HATCH) {
        if ctx.request_action(ActionId::new(3, ACT_HATCH), TransitionMode::Interrupt) {
            with_fly(ctx, |s| s.pending_hatch = false);
        }
        return;
    }
    if action.group != 3 {
        with_fly(ctx, reset_order);
        enter_flight_orbit(ctx);
        return;
    }
    match action.slot {
        ACT_HATCH => {
            with_fly(ctx, |s| s.pending_hatch = false);
            flight_effects(ctx, CLIP_HATCH, ctx.entering_action(), dt);
            let seg = [MotionSegment {
                clip: CLIP_HATCH,
                markers: &[],
                transition: MotionSegment::ON_END,
            }];
            let mut done = false;
            let entering = ctx.entering_action();
            ctx.tick_motion_sequence_with(0, &seg, |_, _| 4., |_, _, _, _| {}, |_| done = true);
            if done || (!entering && ctx.character().motion_sample() >= 52.) {
                enter_flight_orbit(ctx);
            } else {
                ctx.set_motion_speed(1.45);
            }
        }
        ACT_ORBIT => {
            if let Some(Some(kind)) = with_fly(ctx, |s| s.order.map(|_| s.kind)) {
                if !ctx.request_action(ActionId::new(3, kind), TransitionMode::Interrupt) {
                    with_fly(ctx, reset_order);
                }
                return;
            }
            follow_boss(ctx, &boss, dt, slot);
        }
        ACT_DIVE | ACT_HOMING_BOMB | ACT_HARASS => {
            if let Some(left) = with_fly(ctx, |s| s.landed)
                && left > 0.
            {
                if left <= dt {
                    with_fly(ctx, reset_order);
                    enter_flight_orbit(ctx);
                } else {
                    with_fly(ctx, |s| s.landed -= dt);
                    commit_flight(ctx, flight_position(ctx));
                }
                return;
            }
            if action.slot != ACT_HOMING_BOMB
                && let Some(Some(goal)) = with_fly(ctx, |s| s.destination)
                && distance(flight_position(ctx), goal) < 230.
            {
                start_contact(ctx, action.slot);
            }
            attack(ctx, dt);
        }
        _ => {
            with_fly(ctx, reset_order);
            enter_flight_orbit(ctx);
        }
    }
}
pub fn orbit_height(ctx: &MonsterContext<'_>) -> Option<f32> {
    if ctx.current_action().group != 3
        || !matches!(
            ctx.current_action().slot,
            ACT_ORBIT | ACT_HOMING_BOMB | ACT_HARASS | ACT_DIVE
        )
    {
        return None;
    }
    with_fly(ctx, |s| s.altitude).flatten()
}
