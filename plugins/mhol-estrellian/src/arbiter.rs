//! Arbiter Estrellian (灭星龙 / em113_02) standalone custom species & combat AI plugin.
//!
//! Core Loop:
//! - Opening: Immediate stand-up High Roar (`0.133s`, `50m`, OL howl) + fixed 3 Arbiter Butterflies (`em113_03`).
//! - Per living Arbiter Butterfly (0..=5): grants `1.02^N` damage bonus AND `1.02^N` motion speed bonus.
//! - Physical attacks siphon 8%/15%/20% (EX 12%/20%/25%) of all equipped Hunter Art gauges -> Arbiter Energy Pool (0..=100%).
//! - Energy unlocks Dragon attacks (TripleShoot 15%, Blow 30%, ExplodeFull 50%) & Butterfly commands (15%),
//!   plus accelerates Angry/Armor transformation (Bank 1 softened hitzones + boosted tempo).
//! - Charge (`144` / `137`): sit-down (`坐倒`, reaction=1) reduced damage (`HDE_BODY_RUSH`).

use crate::{
    arbiter_flies,
    arbiter_gauge::{self, COOP_STRIKE_DIRECT_COST, move_energy},
    arbiter_orbs::ArbiterOrbs,
    arbiter_tactics::ArbiterTactics,
    port_u02,
    stagger::{StaggerKind, StaggerTracker},
};
use mhgu_sdk::{
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    geometry::{Angle, Bearing},
    monster::{
        ActionDecision, ActionId, BehaviorEvent, MonsterDefinition, MonsterEntity, Replication,
        TransitionMode, ailments, behavior,
        context::{MonsterContext, MotionSegment},
        species,
    },
    particle::Anchor,
    scene::Scene,
    sync::Shared,
};

// ---- LMT Clip Indices (0..=59) ----
const CLIP_IDLE: u16 = 0;
const CLIP_RUN: u16 = 2;
const CLIP_DASH_START: u16 = 3;
const CLIP_DASH_LOOP: u16 = 4;
const CLIP_TURN_L90: u16 = 5;
const CLIP_TURN_R90: u16 = 6;
const CLIP_TURN_L180: u16 = 7;
const CLIP_TURN_R180: u16 = 8;
const CLIP_ROAR: u16 = 9;
const CLIP_ANGRY: u16 = 10;
const CLIP_ASSEMBLE: u16 = 11;
const CLIP_RIGHT_CLAW: u16 = 13;
const CLIP_LEFT_CLAW: u16 = 14;
const CLIP_BACK_TAIL_1: u16 = 15;
const CLIP_BACK_TAIL_2: u16 = 16;
const CLIP_SIDE_FLING_L: u16 = 17;
const CLIP_SIDE_FLING_R: u16 = 18;
const CLIP_CIRCULAR_SLASH: u16 = 19;
const CLIP_RUSH_DRIFT: u16 = 20;
const CLIP_JUMP_PRESSURE: u16 = 22;
const CLIP_FORMATION_A: u16 = 24;
const CLIP_FLINCH: u16 = 26;
const CLIP_FALL_DOWN: u16 = 27;
const CLIP_DIE: u16 = 29;
const CLIP_CIRCLE_L: u16 = 31;
const CLIP_CIRCLE_R: u16 = 32;
const CLIP_STAGGER_SMALL: u16 = 33;
const CLIP_STAGGER_MED_START: u16 = 34;
const CLIP_STAGGER_MED_END: u16 = 35;
const CLIP_DOWN_LOOP: u16 = 36;
const CLIP_STAND_UP: u16 = 37;
const CLIP_TAIL_STUMBLE: u16 = 38;
const CLIP_TAIL_RECOVER: u16 = 39;
const CLIP_PARA_LOOP: u16 = 41;
const CLIP_PARA_END: u16 = 42;
const CLIP_SLEEP_START: u16 = 43;
const CLIP_SIDE_HOP_L: u16 = 45;
const CLIP_SIDE_HOP_R: u16 = 46;
const CLIP_BACK_BITE: u16 = 47;
// Exclusive em013_u02 clips (48..=59)
const CLIP_EXPLODE: u16 = 48;
const CLIP_HEAVY_FORWARD: u16 = 49;
const CLIP_HEAVY_FORWARD_A: u16 = 50;
const CLIP_ROUND_ATTACK: u16 = 51;
const CLIP_TAIL_ATTACK: u16 = 52;
const CLIP_TRIPLE_SHOOT: u16 = 53;
const CLIP_BLOW: u16 = 54;
const CLIP_JUMP_FORWARD: u16 = 55;
const CLIP_JUMP_TURN_L: u16 = 56;
const CLIP_JUMP_TURN_R: u16 = 57;
const CLIP_BACK_WALK: u16 = 58;
const CLIP_RUSH_THUMP_CHANGE: u16 = 59;

// OL WholeBody uses one hit per target across overlapping parts. Switch
// the retained GU shape group, never renew the serial at a limb boundary.
include!("ol_contacts.rs");

#[inline(never)]
fn tick_contact(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, ex: bool) {
    use mhgu_sdk::{combat::collision::Contact, monster::context::AttackChannel};
    let current = contact_track(clip)
        .iter()
        .find(|&&(a, b, ..)| sample >= a && sample < b)
        .filter(|_| clip != CLIP_EXPLODE || !ex || sample >= 182.);
    let key = current.map(|_| {
        (
            clip,
            matches!(clip, CLIP_HEAVY_FORWARD | CLIP_HEAVY_FORWARD_A) && sample >= 103.5,
        )
    });
    let prev = with_state(ctx, |s| core::mem::replace(&mut s.contact, key)).flatten();
    if prev != key && prev.is_some() {
        ctx.close_attacks();
    }
    let Some(&(_, _, row, full, cut)) = current else {
        return;
    };
    if key != prev {
        ctx.open_attack(row);
    }
    // Same embedded primary contact as MonsterContext::live_attack_channel
    // (GU 1.4). Only borrow it for this actor's game-thread callback.
    let status = unsafe { *((ctx.actor_address() + 5160) as *const u32) };
    if status == 0 {
        return;
    }
    let Some(hit) = (unsafe { Contact::from_raw(status + 2456) }) else {
        return;
    };
    if !hit.enabled() || hit.owner_address() != ctx.actor_address() {
        return;
    }
    let idx = if ctx.tail_detached() { cut } else { full };
    if let Some(group) = hit.shape_groups().and_then(|r| r.get(idx)) {
        hit.set_shape_group(group);
    }
    // Keep the single serial alive for the full duration of multi-segment
    // dashes, drifts, and two-pass tail sweeps.
    if matches!(clip, CLIP_DASH_LOOP | CLIP_RUSH_DRIFT | CLIP_BACK_TAIL_2 | CLIP_TAIL_ATTACK) {
        ctx.extend_attack_channel(AttackChannel::Primary, 6.);
    }
    // All three nova bands keep the same HDE power and guard flags.
    if matches!(clip, CLIP_RIGHT_CLAW | CLIP_LEFT_CLAW) && sample >= 63. {
        ctx.set_attack_channel_hit(AttackChannel::Primary, 54, 2);
    }
}

fn combat_contacts(ctx: &mut MonsterContext<'_>, slot: u8, angry: bool) {
    if ctx.entering_action() {
        if with_state(ctx, |s| s.contact.take()).flatten().is_some() {
            ctx.close_attacks();
        }
        return;
    }
    let clip = match slot {
        131 => CLIP_RIGHT_CLAW,
        132 => CLIP_LEFT_CLAW,
        133 | 144 => with_state(ctx, |s| s.active_seq_clip).unwrap_or(CLIP_IDLE),
        134 => CLIP_SIDE_FLING_L,
        135 => CLIP_SIDE_FLING_R,
        136 => CLIP_CIRCULAR_SLASH,
        137 => CLIP_RUSH_DRIFT,
        138 => CLIP_RUSH_THUMP_CHANGE,
        139 => CLIP_JUMP_PRESSURE,
        143 => CLIP_RUN,
        149 => CLIP_BACK_BITE,
        151 => {
            if angry {
                CLIP_HEAVY_FORWARD_A
            } else {
                CLIP_HEAVY_FORWARD
            }
        }
        152 => CLIP_ROUND_ATTACK,
        153 => CLIP_TAIL_ATTACK,
        154 => CLIP_JUMP_FORWARD,
        157 => CLIP_EXPLODE,
        _ => return,
    };
    let mut sample = ctx.character().motion_sample();
    let mut track = clip;
    if matches!(clip, CLIP_DASH_START | CLIP_DASH_LOOP) {
        // OL Dash spans 21a (20 samples) and 21b, without a second hit.
        if clip == CLIP_DASH_LOOP {
            sample += 20.;
        }
        track = CLIP_DASH_LOOP;
    }
    let ex = slot == 157 && with_state(ctx, |s| s.ex_mode).unwrap_or(false);
    tick_contact(ctx, track, sample, ex);
}

const HDE_TREMOR: u16 = 0;
const HDE_JUMP_SLAM: u16 = 7;
const HDE_ROAR_LOW: u16 = 12;
const HDE_ROAR_HIGH: u16 = 13;
const HDE_DRAGON_BREATH: u16 = 18;

const EMC_COMBAT_STATE: u8 = 1;
const OPENING_ARBITER_FLIES: usize = 3; // Opening fixed at 3 butterflies (cap 5)
const ANGRY_DURATION_FRAMES: f32 = 5400.0; // 90s exact rage cycle
const ANGRY_DAMAGE_THRESHOLD: i32 = 1500; // 1500 non-enraged damage -> Rage
const ANGRY_FLY_KILL_THRESHOLD: u8 = 3; // 3 non-enraged butterfly kills -> Rage
pub(crate) const EX_QUEST_NUMBER: u32 = 16000104; // G4 EX 【超特】灭星龙
const EX_PART_BASE_THRESHOLDS: [i32; 8] = [780, 660, 960, 660, 660, 600, 600, 780];
const CAM_SHAKE_JOINT_OFFSET: u32 = 0xc24d8;

// Authentic MHOL 60134 (灭星龙) Normal (Bank 0) & Angry (Bank 1) hitzones.
// [cut, impact, shot, fire, water, thunder, ice, dragon, stun, 0]
static EX_BANK0: [[u8; 10]; 8] = [
    [25, 27, 20, 10, 30, 10, 5, 5, 50, 0],  // 0: Head
    [38, 30, 35, 10, 10, 10, 10, 5, 0, 0],  // 1: Neck
    [30, 32, 30, 10, 25, 10, 5, 5, 0, 0],   // 2: Body
    [25, 30, 20, 10, 20, 10, 10, 5, 0, 0],  // 3: LeftHand
    [25, 30, 20, 10, 20, 10, 10, 5, 0, 0],  // 4: RightHand
    [30, 35, 30, 10, 25, 10, 15, 5, 0, 0],  // 5: LeftFoot
    [30, 35, 30, 10, 25, 10, 15, 5, 0, 0],  // 6: RightFoot
    [22, 20, 15, 10, 20, 10, 15, 5, 0, 0],  // 7: Tail
];
static EX_BANK1: [[u8; 10]; 8] = [
    [60, 65, 55, 10, 35, 10, 10, 5, 80, 0], // 0: Head (MHOL 60134 Angry!)
    [48, 40, 35, 10, 15, 10, 15, 5, 0, 0],  // 1: Neck
    [30, 32, 30, 10, 30, 10, 10, 5, 0, 0],  // 2: Body
    [33, 33, 32, 10, 25, 10, 15, 5, 0, 0],  // 3: LeftHand
    [33, 33, 32, 10, 25, 10, 15, 5, 0, 0],  // 4: RightHand
    [30, 35, 30, 10, 30, 10, 20, 5, 0, 0],  // 5: LeftFoot
    [30, 35, 30, 10, 30, 10, 20, 5, 0, 0],  // 6: RightFoot
    [35, 33, 20, 10, 25, 10, 20, 5, 0, 0],  // 7: Tail
];

static SPECIES: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..species::SpeciesDefinition::custom(
        port_u02::SPECIES,
        port_u02::RESOURCES,
        species::SpeciesName::Localized([
            Some(c"滅星龍"),
            Some(c"Arbiter Estrellian"),
            Some(c"Estrellian Arbitre"),
            Some(c"Arbiter-Estrellian"),
            Some(c"Estrellian Arbitro"),
            Some(c"Estrellian Árbitro"),
            Some(c"멸성룡"),
            Some(c"滅星龍"),
            Some(c"灭星龙"),
        ]),
        species::SpeciesIcon::Texture {
            code: port_u02::ICON_CODE as u32,
            path: c"GUI\\mhol\\species\\em113_02",
        },
    )
};

static HOOKS: behavior::BehaviorHooks = behavior::BehaviorHooks {
    on_spawn: Some(spawned),
    on_action_request: Some(choose_action),
    on_action_tick: Some(tick),
    on_event: Some(on_event),
    ..behavior::BehaviorHooks::EMPTY
};

static AILMENTS: ailments::AilmentRules = ailments::AilmentRules {
    buildup: None,
    base_thresholds: false,
    allow_ground_hold: true,
    allow_capture: false,
    first_poison_tick: 0,
    hold_poison_threshold: false,
    on_reaction_enter: Some(on_reaction_enter),
};

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        hooks: Some(&HOOKS),
        directions: Some(&port_u02::ATTACK_DIRECTIONS),
        ailments: Some(&AILMENTS),
        on_damage_queued: Some(on_damage_queued),
        attack_rate_bonus: Some(on_attack_rate_bonus),
        replication: Some(Replication::Native(&crate::arbiter_flies::CODEC)),
        ..MonsterEntity::new(&SPECIES)
    }],
    ..MonsterDefinition::DEFAULT
};

#[derive(Clone, Copy, PartialEq)]
enum DispatchMode {
    None,
    MorphAngry,
    RoarRefresh,
    ExitAngry,
    Turn { clip: u16, target_yaw: Angle },
}

#[derive(Clone, Copy, Default)]
struct ControlState {
    slot: u8,
    clip: u16,
    index: usize,
    duration: f32,
    magnetic: bool,
    elapsed: f32,
    last: f32,
    stuck: f32,
    recovered: bool,
}

#[derive(Clone, Copy, Default)]
struct ArbiterDeath {
    started: bool,
    landed: bool,
    finished: bool,
    point_seen: bool,
}

struct ArbiterState {
    actor: u32,
    spawn: MonsterSpawn,
    stage: u8, // 0 = Normal, 1 = Stage 2 Armor (<=75% HP), 2 = Stage 3 Unleashed (Rage)
    pre_rage_stage: u8,
    angry: bool,
    angry_timer: f32,
    angry_dmg_accum: i32,
    angry_fly_kills: u8,
    pending_angry: bool,
    pending_rage_exit: bool,
    pending_hp50_roar: bool,
    hp50_triggered: bool,
    zones_applied: bool,
    full_announced: bool,
    energy: f32, // 0.0..=100.0
    fly_points: [[f32; 3]; 3],
    opening_done: bool,
    opening_roar_started: bool,
    opening_flies_filled: bool,
    ex_mode: bool,
    ex_initialized: bool,
    supernova_fly_kills: u8,
    dispatch: DispatchMode,
    prev_curve_yaw: i32,
    prev_curve_clip: u16,
    active_seq_clip: u16,
    side_hop_clip: u16,
    circle_clip: u16,
    stagger: StaggerTracker,
    breaks: PartBreaks,
    active_stagger_kind: Option<StaggerKind>,
    control: ControlState,
    ride: Ride,
    in_air: bool,
    last_action: ActionId,
    death: ArbiterDeath,
    tactics: ArbiterTactics,
    contact: Option<(u16, bool)>,
    pursuit: Pursuit,
    replica: BodyLink,
    jet_ids: [Option<u32>; 3],
    orbs: ArbiterOrbs,
    shot_sample: Option<(f32, [f32; 3])>,
    howl: crate::OwnedEffect,
    howl_ground: crate::OwnedEffect,
    gu_howl: [crate::OwnedEffect; 2],
    mantle: crate::OwnedEffect,
    reaction_age: f32,
    howl_left: f32,
    breath: crate::OwnedEffect,
    charge: crate::OwnedEffect,
    nova_rim: crate::OwnedEffect,
    timeline: Option<(u16, u16)>,
    engaged_area: Option<u8>,
    aura_timer: f32,
    horn_glow_timer: f32,
    alive_flies_cached: usize,
}

static ACTORS: Shared<[Option<ArbiterState>; 10]> = Shared::new([const { None }; 10]);

fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut ArbiterState) -> R) -> Option<R> {
    let slot_idx = ctx.roster_slot()?;
    ACTORS.with(|actors| {
        let slot = &mut actors[slot_idx];
        let reset = slot
            .as_ref()
            .is_none_or(|s| s.actor != ctx.actor_address() || s.spawn != ctx.spawn());
        if reset {
            *slot = Some(ArbiterState {
                actor: ctx.actor_address(),
                spawn: ctx.spawn(),
                breaks: PartBreaks::default(),
                stage: 0,
                pre_rage_stage: 0,
                angry: false,
                angry_timer: 0.0,
                angry_dmg_accum: 0,
                angry_fly_kills: 0,
                pending_angry: false,
                pending_rage_exit: false,
                pending_hp50_roar: false,
                hp50_triggered: false,
                zones_applied: false,
                full_announced: false,
                energy: 25.0, // Initial energy so early combat has Dragon/Butterfly threat right away
                fly_points: [[0.; 3]; 3],
                opening_done: false,
                opening_roar_started: false,
                opening_flies_filled: false,
                ex_mode: false,
                ex_initialized: false,
                supernova_fly_kills: 0,
                dispatch: DispatchMode::None,
                prev_curve_yaw: 0,
                prev_curve_clip: u16::MAX,
                active_seq_clip: CLIP_IDLE,
                side_hop_clip: CLIP_SIDE_HOP_L,
                circle_clip: CLIP_CIRCLE_L,
                stagger: StaggerTracker::new(port_u02::PART_BASE_THRESHOLDS),
                active_stagger_kind: None,
                control: ControlState::default(),
                ride: Ride::default(),
                in_air: false,
                last_action: ActionId::new(0, 0),
                death: ArbiterDeath::default(),
                tactics: ArbiterTactics::default(),
                contact: None,
                pursuit: Pursuit::default(),
                replica: BodyLink::default(),
                jet_ids: [None; 3],
                orbs: ArbiterOrbs::default(),
                shot_sample: None,
                howl: Default::default(),
                howl_ground: Default::default(),
                gu_howl: Default::default(),
                mantle: Default::default(),
                reaction_age: 0.,
                howl_left: 0.,
                breath: Default::default(),
                charge: Default::default(),
                nova_rim: Default::default(),
                timeline: None,
                engaged_area: None,
                aura_timer: 0.0,
                horn_glow_timer: 0.0,
                alive_flies_cached: OPENING_ARBITER_FLIES,
            });
        }
        slot.as_mut().map(f)
    })
}

/// Item 5: Each living Arbiter Butterfly grants `1.02x` multiplier (exact `1.02^N`!).
#[inline]
pub fn butterfly_stack_mult(alive_flies: usize) -> f32 {
    let n = alive_flies.min(arbiter_flies::MAX_ARBITER_FLIES);
    let mut m = 1.0f32;
    for _ in 0..n {
        m *= 1.02;
    }
    m
}

/// Items 5 & 12: Damage bonus via GU `0xc0528` (`1.02^N` per living butterfly, plus exact `1.1x` in Rage!).
pub(crate) extern "C" fn on_attack_rate_bonus(ctx: &MonsterContext<'_>) -> f32 {
    let (flies, angry) = with_state(ctx, |s| (s.alive_flies_cached, s.angry)).unwrap_or((0, false));
    let mult = butterfly_stack_mult(flies) * if angry { 1.1 } else { 1.0 };
    ctx.attack_rate() * (mult - 1.0).max(0.0)
}

/// Items 5 & 12: Motion speed bonus (`1.02^N` per living butterfly, plus exact `1.1x` in Rage!).
fn motion_speed_mult(angry: bool, alive_flies: usize) -> f32 {
    (if angry { 1.1 } else { 1.0 }) * butterfly_stack_mult(alive_flies)
}

fn emit_fx_world(route: usize, pos: [f32; 3], yaw: u16) {
    unsafe {
        let _ = port_u02::EFFECTS.emit(route, Anchor::World(pos, yaw));
    }
}

fn emit_fx_joint(ctx: &MonsterContext<'_>, route: usize, joint: i16) {
    if let Some(parent) = ctx.character().particle_parent() {
        unsafe {
            let _ = port_u02::EFFECTS.emit(
                route,
                Anchor::JointPose {
                    parent,
                    joint,
                    offset: None,
                },
            );
        }
    }
}

fn angle_units(degrees: i16) -> u16 {
    (i32::from(degrees) * 65536 / 360) as u16
}

fn contact(ctx: &MonsterContext<'_>, mut p: [f32; 3]) -> [f32; 3] {
    let base = ctx.character().position();
    p[1] = ctx
        .character()
        .floor_at([p[0], base[1] + 320., p[2]])
        .filter(|&h| (h - base[1]).abs() < 460.)
        .unwrap_or(base[1])
        + 4.;
    p
}

fn muzzle(ctx: &MonsterContext<'_>) -> [f32; 3] {
    let p = ctx.character().position();
    ctx.character()
        .joint_position(50)
        .filter(|&v| (60.0..1700.0).contains(&crate::arbiter_flight::distance(v, p)))
        .unwrap_or_else(|| ctx.world_offset([0., 210., 310.]))
}

// Every route passed here has a bounded lifetime, even if the observer
// service is missing. Never hold an unobserved native handle.
fn transient(route: usize, anchor: Anchor) -> crate::OwnedEffect {
    let fx = crate::OwnedEffect::emit_from(&port_u02::EFFECTS, route, anchor);
    if !fx.active() {
        unsafe {
            port_u02::EFFECTS.emit(route, anchor);
        }
    }
    fx
}

#[inline(never)]
fn start_howl(ctx: &MonsterContext<'_>, scale: f32) {
    // The high-roar hit marker and the OL timeline can cross in one tick.
    if !ctx.in_active_area() || with_state(ctx, |s| s.howl_left > 0.).unwrap_or(true) {
        return;
    }
    let angles = [0, ctx.yaw(), 0];
    let air = transient(
        port_u02::FX_HOWL_AIR,
        Anchor::ScaledWorld {
            position: muzzle(ctx),
            angles,
            scale,
        },
    );
    let ground = transient(
        port_u02::FX_HOWL_FLOOR,
        Anchor::ScaledWorld {
            position: contact(ctx, ctx.character().position()),
            angles,
            scale,
        },
    );
    with_state(ctx, |s| {
        s.howl = air;
        s.howl_ground = ground;
        s.howl_left = 36.;
    });
}

const BLOW_MARKS: [u32; 6] = [113, 127, 141, 155, 169, 182];
const JET_LENGTH: f32 = 620.;

struct Breath {
    mouth: [f32; 3],
    angles: [u16; 3],
    floor: [f32; 3],
    tip: [f32; 3],
}

fn breath_pose(ctx: &MonsterContext<'_>, sample: f32) -> Breath {
    let mouth = muzzle(ctx);
    // OL attaches Blow to HD02. The animated HD00 -> HD02 axis swings
    // right to left. Never aim the plume at a body-centred, inverse fan.
    let heading = ctx
        .character()
        .joint_position(45)
        .and_then(|head| {
            let axis = Bearing::between_xz((head[0], head[2]), (mouth[0], mouth[2]));
            (14.0..170.0).contains(&axis.distance).then_some(axis.yaw)
        })
        .unwrap_or_else(|| {
            let t = ((sample - 113.) / 69.).clamp(0., 1.);
            Angle::from_units(ctx.yaw()).offset((8800. - t * 22000.) as i32)
        });
    let (s, c) = heading.sin_cos();
    let point = |d: f32| [mouth[0] + s * d, mouth[1], mouth[2] + c * d];
    let ground = contact(ctx, point(JET_LENGTH));
    // A constant length keeps the moving mesh, ground contact and hit nodes
    // together without relying on a spawn-time-only particle scale.
    let drop = (mouth[1] - ground[1] - 48.).clamp(-180., 540.);
    let run = libm::sqrtf(JET_LENGTH * JET_LENGTH - drop * drop);
    let mut tip = point(run);
    tip[1] -= drop;
    let pitch = Angle::from_radians(libm::atan2f(drop, run));
    Breath {
        mouth,
        angles: [pitch.units(), heading.units(), 0],
        floor: contact(ctx, tip),
        tip,
    }
}

// One native serial per section for the entire sweep. The floor decals
// are only visuals and must not determine when the beam can hit.
#[inline(never)]
fn update_breath_hits(ctx: &mut MonsterContext<'_>, active: bool) {
    let Some(mut ids) = with_state(ctx, |s| core::mem::take(&mut s.jet_ids)) else {
        return;
    };
    if !active {
        for id in ids.into_iter().flatten() {
            ctx.cancel_world_attack(id);
        }
        return;
    }
    let beam = breath_pose(ctx, ctx.character().motion_sample());
    for (slot, t) in ids.iter_mut().zip([0.10_f32, 0.55, 1.]) {
        let p = core::array::from_fn(|i| beam.mouth[i] + (beam.tip[i] - beam.mouth[i]) * t);
        if let Some(id) = *slot {
            if !ctx.sustain_world_attack_swept(id, p) {
                ctx.sustain_world_attack(id, p);
            }
        } else {
            *slot = ctx.spawn_world_attack(&mhgu_sdk::monster::world::WorldAttack {
                row: HDE_DRAGON_BREATH,
                yaw: beam.angles[1],
                position: p,
                scale: 1.,
                delay: 0.,
                elapsed: 0.,
                damage_flags: 0,
            });
        }
    }
    with_state(ctx, |s| s.jet_ids = ids);
}

#[inline(never)]
fn tick_blow(ctx: &MonsterContext<'_>, sample: f32, prev: Option<u16>) {
    if !(31.0..195.).contains(&sample) || !ctx.in_active_area() {
        with_state(ctx, |s| {
            s.breath = Default::default();
            s.mantle = Default::default();
        });
        return;
    }
    let Breath {
        mouth, angles, floor, ..
    } = breath_pose(ctx, sample);
    let Some((mist, mut core)) = with_state(ctx, |s| {
        (core::mem::take(&mut s.breath), core::mem::take(&mut s.mantle))
    }) else {
        return;
    };
    mist.pose(mouth, angles);
    let crossed = |t: u32| sample >= t as f32 && prev.is_some_and(|p| u32::from(p) < t);
    if crossed(105) {
        core = transient(
            port_u02::FX_BLOW_MANTLE,
            Anchor::ScaledWorld {
                position: mouth,
                angles,
                scale: 1.,
            },
        );
    }
    if sample >= 105. {
        core.pose(mouth, angles);
        for stamp in BLOW_MARKS {
            if crossed(stamp) {
                emit_fx_world(port_u02::FX_BLOW_FLOOR, floor, angles[1]);
            }
        }
    }
    with_state(ctx, |s| {
        s.breath = mist;
        s.mantle = core;
    });
}

// A howl is owned by the action that created it. Do not rely on the final
// transparent key to release the GU particle unit or on a later marker firing.
#[inline(never)]
fn tick_howl(ctx: &MonsterContext<'_>, dt: f32, cancel: bool) {
    let retired = with_state(ctx, |s| {
        if s.howl_left <= 0. {
            return None;
        }
        s.howl_left -= dt;
        if cancel || s.howl_left <= 0. {
            s.howl_left = 0.;
            Some((
                core::mem::take(&mut s.howl),
                core::mem::take(&mut s.howl_ground),
                core::mem::take(&mut s.gu_howl),
            ))
        } else {
            None
        }
    });
    drop(retired);
}

fn emit_clip_timeline(ctx: &MonsterContext<'_>, clip: u16) {
    let sample = ctx.character().motion_sample();
    if !sample.is_finite() {
        return;
    }
    let cur = sample.max(0.) as u16;
    let Some((prev, angry)) = with_state(ctx, |s| {
        let prev = match s.timeline {
            Some((c, f)) if c == clip && cur >= f => Some(f),
            // A new segment may still expose the previous clip's last pose.
            _ if cur > 8 => Some(cur),
            _ => None,
        };
        s.timeline = Some((clip, cur));
        (prev, s.angry)
    }) else {
        return;
    };
    let crossed = |stamp: u16| stamp <= cur && prev.is_none_or(|p| stamp > p);
    for &[stamp, audio, ..] in port_u02::EVENTS.get(usize::from(clip)).copied().unwrap_or(&[]) {
        if audio != 255 && crossed(stamp) {
            port_u02::SOUND.play_monster_at(ctx, audio as u8, ctx.character().position());
        }
    }
    if !ctx.in_active_area() {
        if clip == CLIP_BLOW {
            tick_blow(ctx, sample, prev);
        }
        return;
    }
    if clip == CLIP_EXPLODE {
        // Same centre, sample boundaries and model scale as Root180..250.
        let (ex, start) =
            with_state(ctx, |s| (s.ex_mode, if s.ex_mode { 182 } else { 180 })).unwrap_or((false, 180));
        for (stamp, radius) in [(start, 700.), (204, 1200.), (228, 1700.)] {
            if crossed(stamp) {
                let scale = ctx.character().scale()[0];
                let scale = if scale.is_finite() && scale > 0. {
                    scale
                } else if ex {
                    0.77 * 1.12
                } else {
                    0.77
                };
                let ring = transient(
                    port_u02::FX_NOVA_RIM,
                    Anchor::ScaledWorld {
                        position: contact(ctx, ctx.simulation_position()),
                        angles: [0, ctx.yaw(), 0],
                        scale: radius * scale / 1000.,
                    },
                );
                with_state(ctx, |s| s.nova_rim = ring);
            }
        }
        if crossed(252) {
            with_state(ctx, |s| s.nova_rim = Default::default());
        }
    }
    for &[stamp, route, joint, mode, scale, x, y, z, pitch, yaw, roll] in crate::ol_fx::VISUALS
        .get(usize::from(clip))
        .copied()
        .unwrap_or(&[])
    {
        if !crossed(stamp as u16) || (mode == 1 && angry) || (mode == 2 && !angry) {
            continue;
        }
        let route = route as usize;
        let angles = [
            angle_units(pitch),
            ctx.yaw().wrapping_add(angle_units(yaw)),
            angle_units(roll),
        ];
        let pos = if joint == 255 {
            ctx.world_offset([x as f32, y as f32, z as f32])
        } else {
            ctx.character()
                .joint_position(joint as u16)
                .unwrap_or_else(|| ctx.character().position())
        };
        if route == port_u02::FX_BREATH_FX {
            let Breath {
                mouth: origin,
                angles: rotation,
                ..
            } = breath_pose(ctx, sample);
            let fx = transient(
                port_u02::FX_BLOW_AIR,
                Anchor::ScaledWorld {
                    position: origin,
                    angles: rotation,
                    scale: 1.,
                },
            );
            with_state(ctx, |s| s.breath = fx);
            continue;
        }
        if route == port_u02::FX_HOWL {
            start_howl(ctx, scale as f32 / 100.);
            continue;
        }
        if crate::ol_fx::GROUND.contains(&route) {
            let impact = if clip == CLIP_TAIL_ATTACK && joint == 255 {
                ctx.character()
                    .joint_position(port_u02::JOINT_TAIL as u16)
                    .unwrap_or(pos)
            } else {
                pos
            };
            unsafe {
                port_u02::EFFECTS.emit(
                    route,
                    Anchor::ScaledWorld {
                        position: contact(ctx, impact),
                        angles: [0, angles[1], 0],
                        scale: scale as f32 / 100.,
                    },
                );
            }
            continue;
        }
        // Impacts stay where the foot touched the ground. Other 1:1 emitters follow the bone.
        let anchor = if joint != 255
            && scale == 100
            && pitch != -90
            && let Some(parent) = ctx.character().particle_parent()
        {
            if pitch == 0 && yaw == 0 && roll == 0 {
                Anchor::Joint {
                    parent,
                    joint,
                    offset: None,
                }
            } else {
                Anchor::JointAngles {
                    parent,
                    joint,
                    offset: None,
                    angles,
                }
            }
        } else {
            let mut angles = angles;
            if joint != 255 && pitch == -90 {
                angles[0] = 0;
            }
            Anchor::ScaledWorld {
                position: pos,
                angles,
                scale: scale as f32 / 100.,
            }
        };
        if clip == CLIP_EXPLODE && route == port_u02::FX_EXPLODE_CHARGE {
            let fx = crate::OwnedEffect::emit_from(&port_u02::EFFECTS, route, anchor);
            if !fx.active() {
                unsafe {
                    port_u02::EFFECTS.emit(route, anchor);
                }
            }
            with_state(ctx, |s| s.charge = fx);
        } else {
            unsafe {
                port_u02::EFFECTS.emit(route, anchor);
            }
        }
    }
    if clip == CLIP_BLOW {
        tick_blow(ctx, sample, prev);
    }
}

fn apply_curve_yaw(ctx: &mut MonsterContext<'_>, clip: u16) {
    let sample = ctx.character().motion_sample();
    if !sample.is_finite() {
        return;
    }
    let target = port_u02::clip_yaw_delta(clip, sample);
    let delta = with_state(ctx, |s| {
        if s.prev_curve_clip != clip {
            s.prev_curve_clip = clip;
            s.prev_curve_yaw = target;
            return 0;
        }
        let d = target - s.prev_curve_yaw;
        s.prev_curve_yaw = target;
        d
    })
    .unwrap_or(0);
    if delta != 0 && ctx.locally_owned() {
        let cur = Angle::from_units(ctx.yaw());
        ctx.set_yaw(cur.offset(delta));
    }
}

/// Smooth angular steering helper (Item 9: eliminates 1-frame yaw snaps!).
fn steer_toward_target(ctx: &mut MonsterContext<'_>, max_step: i32) {
    if !ctx.locally_owned() {
        return;
    }
    if let Some((target, _, _)) = target_pos_and_bearing(ctx) {
        let p = ctx.character().position();
        let aim = Bearing::between_xz((p[0], p[2]), (target[0], target[2])).yaw;
        let cur = Angle::from_units(ctx.yaw());
        let max_step = (max_step as f32 * scene_frames().clamp(0., 3.)) as i32;
        let step = i32::from(cur.delta_to(aim)).clamp(-max_step, max_step);
        if step != 0 {
            ctx.set_yaw(cur.offset(step));
        }
    }
}

#[inline(never)]
fn apply_stage_visibility(ctx: &mut MonsterContext<'_>, stage: u8, dead: bool, sleeping: bool) {
    let tail_intact = !ctx.tail_detached();
    let missing = with_state(ctx, |s| {
        s.breaks.seen >> 1 | (u8::from(s.breaks.tail_cracked) << 4)
    }).unwrap_or(0);
    super::draw_shell(ctx, stage, missing, true);
    ctx.set_draw_group_visible(port_u02::GROUP_BODY_MAIN, stage < 2);
    ctx.set_draw_group_visible(port_u02::GROUP_TAIL_INTACT, tail_intact && stage < 2);
    ctx.set_draw_group_visible(port_u02::GROUP_STAGE1_CHEST, stage == 0 && missing & 2 == 0);
    // Only display a rig copy for a missing remote actor, never over a live one.
    for i in 0..10 {
        ctx.set_draw_group_visible(port_u02::GROUP_FLYING_BUTTERFLIES + i, false);
    }
    if !dead && !ctx.locally_owned() {
        arbiter_flies::draw_missing(ctx);
    }
    let eyes_closed = dead || sleeping;
    ctx.set_draw_group_visible(port_u02::GROUP_OPEN_EYES, !eyes_closed);
    ctx.set_draw_group_visible(port_u02::GROUP_CLOSED_EYES, eyes_closed);
    match stage {
        0 => {
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE1_ARMOR, true);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE2_BUTTERFLY, false);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE3_UNLEASHED, false);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE2_TAIL_INTACT, false);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE3_TAIL_INTACT, false);
        }
        1 => {
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE1_ARMOR, true);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE2_BUTTERFLY, true);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE3_UNLEASHED, false);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE2_TAIL_INTACT, tail_intact);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE3_TAIL_INTACT, false);
        }
        _ => {
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE1_ARMOR, false);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE2_BUTTERFLY, false);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE3_UNLEASHED, true);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE2_TAIL_INTACT, false);
            ctx.set_draw_group_visible(port_u02::GROUP_STAGE3_TAIL_INTACT, tail_intact);
        }
    }
}

fn is_control_slot(slot: u8) -> bool {
    matches!(slot, 29..=32 | 69 | 96..=102)
}

fn is_high_cc(action: ActionId) -> bool {
    matches!(action.group, 10 | 11 | 13)
}

fn is_true_control_cc(action: ActionId) -> bool {
    matches!(action.group, 11 | 13)
        || (action.group == 10 && (is_control_slot(action.slot) || matches!(action.slot,154..=174)))
}

fn compute_is_airborne(action: ActionId, sample: f32) -> bool {
    if action.group != 3 || !sample.is_finite() {
        return false;
    }
    match action.slot {
        // JumpPressure (139): true high-altitude airborne window (b0.y >= 550cm, peak 899cm).
        // Low ground hops (SideHop 148 = 395cm, JumpForward 153 = 387cm, JumpTurn 154 = 451cm)
        // must NOT trigger AirDunk (starts at b0.y = 592->815cm).
        139 => (104.0..=198.0).contains(&sample),
        _ => false,
    }
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    unsafe {
        port_u02::EFFECTS.preload();
        port_u02::SOUND.preload();
    }
    ACTORS.with(|actors| {
        for s in actors {
            if s.as_ref().is_some_and(|st| st.actor == ctx.actor_address()) {
                *s = None;
            }
        }
    });
    apply_stage_visibility(ctx, 0, false, false);
}

unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    arbiter_flies::reset_flock();
    arbiter_gauge::reset();
    apply_stage_visibility(ctx, 0, false, false);
    with_state(ctx, |s| {
        s.tactics = Default::default();
        s.stagger = StaggerTracker::new(port_u02::PART_BASE_THRESHOLDS);
        s.breaks = PartBreaks::default();
        s.active_stagger_kind = None;
        s.control = ControlState::default();
        s.ride = Ride::default();
        s.full_announced = false;
        s.replica = BodyLink::default();
        s.in_air = false;
        s.opening_done = false;
        s.opening_roar_started = false;
        s.opening_flies_filled = false;
        s.ex_mode = false;
        s.ex_initialized = false;
        s.supernova_fly_kills = 0;
        s.stage = 0;
        s.pre_rage_stage = 0;
        s.angry = false;
        s.angry_timer = 0.0;
        s.angry_dmg_accum = 0;
        s.angry_fly_kills = 0;
        s.pending_angry = false;
        s.pending_rage_exit = false;
        s.pending_hp50_roar = false;
        s.hp50_triggered = false;
        s.energy = 25.0;
        s.zones_applied = false;
    });
}

pub(crate) extern "C" fn on_damage_queued(ctx: &MonsterContext<'_>, part: u8, amount: i32) {
    if !ctx.locally_owned() || amount <= 0 {
        return;
    }
    let action = ctx.current_action();
    let in_cc = is_high_cc(action);
    let sample = ctx.character().motion_sample();
    let in_air = compute_is_airborne(action, sample);
    with_state(ctx, |s| {
        s.in_air = in_air;
        let _ = s.stagger.on_damage(part, amount, in_cc, in_air);
        s.breaks.damage(part, amount);
        // Item 12: Every 1500 damage dealt while non-enraged triggers Rage!
        if !s.angry && !s.pending_angry {
            s.angry_dmg_accum = s.angry_dmg_accum.saturating_add(amount);
            if s.angry_dmg_accum >= ANGRY_DAMAGE_THRESHOLD {
                s.angry_dmg_accum = 0;
                s.pending_angry = true;
            }
        }
    });
}

extern "C" fn on_reaction_enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    with_state(ctx, |s| {
        s.prev_curve_yaw = 0;
        s.reaction_age = 0.;
        s.timeline = None;
        let previous_reaction = s.control.clip != 0;
        s.control = ControlState::default();
        if is_control_slot(action.slot) || matches!(action.slot, 154..=174) {
            s.stagger.cancel_active();
            s.active_stagger_kind = None;
            s.in_air = false;
        } else if previous_reaction || s.stagger.active.is_some() {
            // Native topple 167 has no StaggerTracker record. Its kind must not
            // leak into a new reaction even if GU never went through combat.
            s.stagger.finish_reaction();
            s.active_stagger_kind = None;
        }
    });
}

unsafe extern "C" fn on_event(_ctx: &mut MonsterContext<'_>, _event: BehaviorEvent) {}

// Respect GU's aggro selection, but read the live actor, not status+464.
fn live_target(ctx: &MonsterContext<'_>, hunters: &[Option<[f32; 3]>; 4]) -> Option<(usize, [f32; 3])> {
    let p = ctx.character().position();
    let primary = ctx.primary_hunter().map(usize::from);
    hunters
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let point = (*v)?;
            point.iter().all(|x| x.is_finite()).then_some((i, point))
        })
        .min_by(|(i, a), (j, b)| {
            let score = |slot, pt: [f32; 3]| {
                if Some(slot) == primary {
                    -1.
                } else {
                    libm::hypotf(pt[0] - p[0], pt[2] - p[2])
                }
            };
            score(*i, *a).total_cmp(&score(*j, *b))
        })
}

#[inline(never)]
fn target_pos_and_bearing(ctx: &MonsterContext<'_>) -> Option<([f32; 3], i16, f32)> {
    let pos = ctx.character().position();
    let (_, target) = live_target(ctx, &ctx.hunters_in_area())?;
    let b = Bearing::between_xz((pos[0], pos[2]), (target[0], target[2]));
    let cur = Angle::from_units(ctx.yaw());
    Some((target, cur.delta_to(b.yaw), b.distance))
}

#[derive(Default)]
struct Pursuit {
    last: f32,
    travel: f32,
    direction: u16,
    blocked: bool,
    locked: bool,
}

// GU adaptation of JumpPressure_Normal and RushThumpChange. Their XZ LMT
// tracks are neutral. Aim during startup, then commit to limited travel.
// Always integrate differences of animation time, including marker skips.
#[inline(never)]
fn pursuit(ctx: &mut MonsterContext<'_>, jump: bool) {
    if !ctx.locally_owned() {
        // Keep a passive plan so GU can transfer AI ownership mid-lunge
        // without locking onto a different hunter and restarting the travel.
        with_state(ctx, |s| {
            let slot = if jump { 139 } else { 138 };
            if let Some(q) = s.replica.received.filter(|q| q.slot == slot && q.age <= 16.) {
                s.pursuit = Pursuit {
                    last: q.progress,
                    direction: q.yaw,
                    travel: q.travel,
                    locked: q.moving,
                    blocked: q.blocked,
                };
            } else if ctx.entering_action() {
                s.pursuit = Default::default();
            }
        });
        return;
    }
    if ctx.entering_action() {
        with_state(ctx, |s| s.pursuit = Default::default());
        return;
    }
    let sample = ctx.character().motion_sample();
    if !sample.is_finite() || sample < 0. {
        return;
    }
    let (start, end) = if jump { (88., 200.) } else { (58., 98.) };
    let Some(mut plan) = with_state(ctx, |s| core::mem::take(&mut s.pursuit)) else {
        return;
    };
    if sample > plan.last && plan.last < end && !plan.blocked {
        let elapsed = (sample - plan.last).min(4.);
        if plan.last < start || (!jump && sample < 84.) {
            let target = target_pos_and_bearing(ctx);
            if let Some((_, bearing, d)) = target {
                // RushThumpChange tracks an entity for the launch, up to 70 deg/s.
                let limit = if plan.last < start { 550. } else { 127. };
                let max = (limit * scene_frames().clamp(0., 3.)) as i32;
                if plan.last < start || (d > 350. && bearing.unsigned_abs() < 12743) {
                    let next = Angle::from_units(ctx.yaw()).offset(i32::from(bearing).clamp(-max, max));
                    ctx.set_yaw(next);
                    plan.direction = next.units();
                }
                if !plan.locked && sample >= start {
                    plan.locked = true;
                    plan.travel = if jump {
                        (d - 85.).clamp(0., 540.)
                    } else {
                        (d + 385.).clamp(840., 2700.)
                    };
                }
            } else if sample >= start {
                plan.blocked = true;
            }
        }
        if plan.locked && sample > start {
            let fraction = |t| travel_fraction(jump, t);
            let step = plan.travel * (fraction(sample) - fraction(plan.last.max(sample - elapsed)));
            let from = ctx.simulation_position();
            let (sn, cs) = Angle::from_units(plan.direction).sin_cos();
            let to = [from[0] + sn * step, from[1], from[2] + cs * step];
            let raised = |v: [f32; 3]| [v[0], v[1] + 115., v[2]];
            let floor = ctx.character().floor_at([to[0], from[1] + 230., to[2]]);
            if ctx.terrain_blocks_path(raised(from), raised(to)) == Some(true)
                || floor.is_some_and(|h| !h.is_finite() || (h - from[1]).abs() > 210.)
            {
                plan.blocked = true;
            } else {
                ctx.set_simulation_position(to);
            }
        }
        plan.last = sample;
    }
    with_state(ctx, |s| s.pursuit = plan);
}

unsafe extern "C" fn choose_action(
    ctx: &mut MonsterContext<'_>,
    requested: ActionId,
    mode: TransitionMode,
) -> ActionDecision {
    if !ctx.locally_owned() || ctx.health().0 == 0 {
        return ActionDecision::Native;
    }
    // Only the initial discovery uses the stand-up low roar.
    if requested == ActionId::new(3, 128) && with_state(ctx, |s| s.opening_done) == Some(true) {
        return ActionDecision::Replace {
            action: ActionId::new(3, 129),
            mode,
        };
    }
    if requested != ActionId::new(3, 146) {
        return ActionDecision::Native;
    }

    let Some((_, bearing, dist)) = target_pos_and_bearing(ctx) else {
        return ActionDecision::Replace {
            action: ActionId::new(3, 147),
            mode,
        };
    };
    let tail_intact = !ctx.tail_detached();
    let alive_flies = arbiter_flies::alive_count();

    let ready = with_state(ctx, |s| s.ex_mode && s.tactics.ex.terminal && s.angry).unwrap_or(false)
        && alive_flies >= 3
        && arbiter_flies::cross_ready();
    let next_slot = with_state(ctx, |s| {
        s.tactics.ex.pair_ready = ready;
        s.tactics.ex.blocked = s.orbs.pending();
        s.prev_curve_yaw = 0;
        let slot = s.tactics.choose(
            s.angry,
            s.energy,
            bearing,
            dist,
            tail_intact,
            alive_flies,
            s.ex_mode,
        );
        if s.ex_mode && slot == 155 {
            s.orbs.empower(s.tactics.ex.empowered);
        }
        let cost = f32::from(move_energy(slot).cost_pct);
        if cost > 0.0 {
            s.energy = (s.energy - cost).max(0.0);
        }
        if slot == 148 {
            s.side_hop_clip = if bearing > 0 {
                if bearing.unsigned_abs() > 18000 {
                    CLIP_JUMP_TURN_L
                } else {
                    CLIP_SIDE_HOP_L
                }
            } else if bearing.unsigned_abs() > 18000 {
                CLIP_JUMP_TURN_R
            } else {
                CLIP_SIDE_HOP_R
            };
        } else if slot == 145 {
            s.circle_clip = if bearing > 0 { CLIP_CIRCLE_L } else { CLIP_CIRCLE_R };
        }
        slot
    })
    .unwrap_or(147);

    if matches!(next_slot, 151 | 152 | 154) && ex_finisher(ctx) {
        let facing = Angle::from_units(ctx.yaw());
        ctx.set_yaw(facing.offset(i32::from(bearing).clamp(-8500, 8500)));
    }
    ActionDecision::Replace {
        action: ActionId::new(3, next_slot),
        mode,
    }
}

/// Item 10: Early transition cutoffs trimming dead settle tails (after active motion) while safely after all hitboxes/curves.
fn clip_early_end(clip: u16) -> Option<f32> {
    match clip {
        CLIP_TURN_L90 | CLIP_TURN_R90 => Some(76.0),
        CLIP_TURN_L180 | CLIP_TURN_R180 => Some(94.0),
        CLIP_ROAR => Some(120.0),
        CLIP_ANGRY => Some(228.0),
        CLIP_RIGHT_CLAW | CLIP_LEFT_CLAW => Some(108.0),
        CLIP_SIDE_FLING_L | CLIP_SIDE_FLING_R => Some(205.0),
        CLIP_CIRCULAR_SLASH => Some(290.0),
        CLIP_RUSH_DRIFT => Some(118.0),
        CLIP_JUMP_PRESSURE => Some(287.0),
        CLIP_FORMATION_A => Some(226.0),
        CLIP_CIRCLE_L | CLIP_CIRCLE_R => Some(202.0),
        CLIP_SIDE_HOP_L | CLIP_SIDE_HOP_R => Some(102.0),
        CLIP_BACK_BITE => Some(278.0),
        CLIP_EXPLODE => Some(386.0),
        CLIP_HEAVY_FORWARD | CLIP_HEAVY_FORWARD_A => Some(218.0),
        CLIP_ROUND_ATTACK => Some(304.0),
        CLIP_TAIL_ATTACK => Some(224.0),
        CLIP_TRIPLE_SHOOT => Some(316.0),
        CLIP_BLOW => Some(278.0),
        CLIP_JUMP_FORWARD => Some(86.0),
        CLIP_JUMP_TURN_L | CLIP_JUMP_TURN_R => Some(138.0),
        CLIP_BACK_WALK => Some(118.0),
        CLIP_RUSH_THUMP_CHANGE => Some(202.0),
        _ => None,
    }
}

/// Items 9 & 10: Seamless pose-preserving single-clip runner using `schedule_emc()` + early recovery cutoffs.
fn run_single_clip_with_finish(
    ctx: &mut MonsterContext<'_>,
    clip: u16,
    markers: &[u32],
    speed: f32,
    use_schedule: bool,
    mut on_marker: impl FnMut(&mut MonsterContext<'_>, u32),
    mut on_finish: impl FnMut(&mut MonsterContext<'_>),
) {
    let entering = ctx.entering_action();
    if entering {
        with_state(ctx, |s| {
            s.timeline = None;
            s.prev_curve_yaw = 0;
            s.prev_curve_clip = clip;
        });
    }
    let seg = [MotionSegment {
        clip,
        markers,
        transition: MotionSegment::ON_END,
    }];
    let mut completed = false;
    ctx.tick_motion_sequence_with(
        0,
        &seg,
        |_, _| 5.0,
        |ctx, _, frame, _| on_marker(ctx, frame),
        |ctx| {
            ctx.close_attacks();
            completed = true;
            on_finish(ctx);
            if use_schedule {
                ctx.schedule_emc();
            } else {
                ctx.resume_emc();
            }
        },
    );
    if !completed {
        if !entering {
            emit_clip_timeline(ctx, clip);
            apply_curve_yaw(ctx, clip);
            if use_schedule
                && ctx.locally_owned()
                && let Some(cut) = clip_early_end(clip)
            {
                let sample = ctx.character().motion_sample();
                if sample.is_finite() && sample >= cut {
                    ctx.close_attacks();
                    on_finish(ctx);
                    ctx.schedule_emc();
                    return;
                }
            }
        }
        ctx.set_motion_speed(speed);
    }
}

fn run_single_clip(
    ctx: &mut MonsterContext<'_>,
    clip: u16,
    markers: &[u32],
    speed: f32,
    on_marker: impl FnMut(&mut MonsterContext<'_>, u32),
) {
    run_single_clip_with_finish(ctx, clip, markers, speed, true, on_marker, |_| {});
}

// Group 10 can hold a single animation past its final frame, so use the
// reaction clock for periodic sleep particles and one-shot hit cues.
#[inline(never)]
fn reaction_visuals(ctx: &MonsterContext<'_>, slot: u8) {
    let dt = scene_frames().clamp(0., 3.);
    let Some((old, age, part)) = with_state(ctx, |s| {
        let old = s.reaction_age;
        s.reaction_age += dt;
        (
            old,
            s.reaction_age,
            s.stagger.active.or(s.stagger.pending_trigger).map(|v| v.part),
        )
    }) else {
        return;
    };
    if !ctx.in_active_area() {
        return;
    }
    let cross = |t: f32| old < t && age >= t;
    let trapped = ctx.trap_frames() > 0.;
    if trapped && cross(18.) {
        emit_fx_world(
            port_u02::FX_TRAP_DUST,
            contact(ctx, ctx.character().position()),
            ctx.yaw(),
        );
    }
    if matches!(slot, 29 | 30 | 69) {
        for &[f, ..] in crate::ol_fx::VISUALS[44] {
            let n = if old < 128. {
                0.
            } else {
                libm::floorf((old - 128.) / 160.)
            };
            if cross(128. + n * 160. + f as f32) {
                emit_fx_joint(
                    ctx,
                    if trapped {
                        port_u02::FX_TRAP_SLEEP
                    } else {
                        port_u02::FX_SLEEP
                    },
                    50,
                );
            }
        }
    } else if !is_control_slot(slot) {
        let bones: &[u16] = match part {
            Some(0) if cross(18.) => &[41],
            Some(2) if cross(18.) => &[15, 16],
            Some(3) if cross(27.) => &[18],
            Some(4) if cross(27.) => &[30],
            _ => &[],
        };
        // Ordinary flinches use smaller fragments. Breaks are handled separately.
        for &b in bones {
            if let Some(point) = ctx.character().joint_position(b) {
                unsafe {
                    port_u02::EFFECTS.emit(
                        port_u02::FX_BREAK,
                        Anchor::ScaledWorld {
                            position: point,
                            angles: [0, ctx.yaw(), 0],
                            scale: if b >= 18 && b <= 30 { 0.55 } else { 0.85 },
                        },
                    );
                }
            }
        }
    }
}

// 10/31 also belongs to the SDK ground hold. Only GU/weapon may end that timer.
fn synthetic_hold(ctx: &MonsterContext<'_>) -> bool {
    let status = unsafe { *((ctx.actor_address() + 5160) as *const u32) };
    status != 0 && unsafe { *((status + 24072) as *const u8) } & 4 == 0
}

include!("arbiter_mount.rs");

fn reaction_path(kind: StaggerKind) -> &'static [u16] {
    match kind {
        StaggerKind::Small => &[CLIP_STAGGER_SMALL],
        StaggerKind::Medium => &[CLIP_STAGGER_MED_START, CLIP_STAGGER_MED_END],
        StaggerKind::Large => &[
            CLIP_FLINCH,
            CLIP_DOWN_LOOP,
            CLIP_DOWN_LOOP,
            CLIP_DOWN_LOOP,
            CLIP_STAND_UP,
        ],
        StaggerKind::AirDunk => &[
            CLIP_FALL_DOWN,
            28,
            CLIP_DOWN_LOOP,
            CLIP_DOWN_LOOP,
            CLIP_DOWN_LOOP,
            CLIP_STAND_UP,
        ],
        StaggerKind::TailBreak1 => &[CLIP_TAIL_STUMBLE, CLIP_STAND_UP],
        StaggerKind::TailSever => &[CLIP_TAIL_STUMBLE, CLIP_TAIL_RECOVER],
    }
}

#[inline(never)]
fn tick_reactions(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    if action.group != 10 {
        return false;
    }
    ctx.close_attacks();
    let slot = action.slot;
    let timed = is_control_slot(slot);
    let dt = scene_frames().clamp(0., 3.);
    let Some((mut c, kind)) = with_state(ctx, |s| {
        if s.control.slot != slot || ctx.entering_action() {
            if s.control.clip != 0 {
                s.stagger.finish_reaction();
                s.active_stagger_kind = None;
                s.reaction_age = 0.;
            }
            s.control = ControlState::default();
        }
        if s.control.clip == 0 {
            s.control.slot = slot;
            s.control.duration = ctx.ailment_frames();
            s.control.magnetic = slot == 31 && synthetic_hold(ctx);
            if timed {
                s.stagger.cancel_active();
                s.active_stagger_kind = None;
            } else if slot == 167 {
                // Native mount/weapon ground topple, including the magnet finisher.
                s.active_stagger_kind = Some(StaggerKind::Large);
            } else if s.active_stagger_kind.is_none() {
                s.active_stagger_kind =
                    Some(s.stagger.begin_reaction(ctx.break_reaction_part(), s.in_air).kind);
            }
        }
        (s.control, s.active_stagger_kind.unwrap_or(StaggerKind::Small))
    }) else {
        return true;
    };
    reaction_visuals(ctx, slot);
    let path = reaction_path(kind);
    let entry = c.clip == 0;
    let sample = ctx.character().motion_sample();
    if !entry {
        if c.clip != 44 {
            emit_clip_timeline(ctx, c.clip);
        }
        c.elapsed += dt;
        c.stuck = if !sample.is_finite() || (sample - c.last).abs() < 0.001 {
            c.stuck + dt
        } else {
            0.
        };
        c.last = sample;
    }
    // Guard against a missing terminal flag, and stale flags on the first blended pose.
    // Clip 27 (e031_64) finishes descent at f=56 (matching Clip 28 f=0) then freezes f=56..112!
    let length = match c.clip {
        26 => 211,
        27 => 56,
        28 => 67,
        33 => 91,
        34 => 103,
        35 => 107,
        36 => 71,
        37 => 115,
        38 => 85,
        39 => 145,
        41 => 97,
        42 => 101,
        43 => 243,
        44 => 159,
        _ => 250,
    } as f32;
    let end = !entry
        && c.elapsed >= 4.
        && (ctx.character().motion_ended() || sample >= length - 1. || c.elapsed > length + 18.);
    let expired = ctx.ailment_frames() <= 0. && (slot < 96 || ctx.trap_frames() <= 0.);
    let mut start = 0;
    let next = if entry {
        Some(match slot {
            29 => CLIP_SLEEP_START,
            30 => 44,
            69 => CLIP_STAND_UP,
            31 if c.magnetic => CLIP_FLINCH,
            31 | 96..=102 => CLIP_PARA_LOOP,
            32 => CLIP_FLINCH,
            _ => path[0],
        })
    } else if c.recovered {
        None
    } else if matches!(slot, 29 | 30)
        && ((slot == 29 && end) || (slot == 30 && expired))
        && ctx.locally_owned()
    {
        if slot == 29 {
            ctx.set_ailment_frames(c.duration);
        }
        ctx.request_action(
            ActionId::new(10, if slot == 29 { 30 } else { 69 }),
            TransitionMode::Interrupt,
        );
        return true;
    } else if !timed && end {
        c.index += 1;
        c.recovered = c.index >= path.len();
        path.get(c.index).copied()
    } else if timed {
        match c.clip {
            CLIP_STAND_UP | CLIP_PARA_END => {
                c.recovered = end;
                None
            }
            CLIP_PARA_LOOP if expired => Some(CLIP_PARA_END),
            CLIP_PARA_LOOP if end || sample >= 94. && c.elapsed >= 4. => {
                start = 11;
                Some(CLIP_PARA_LOOP)
            }
            CLIP_FLINCH if c.magnetic && expired => Some(CLIP_STAND_UP),
            CLIP_FLINCH if end => {
                if slot == 32 && ctx.locally_owned() {
                    ctx.set_ailment_frames(c.duration);
                }
                Some(CLIP_DOWN_LOOP)
            }
            CLIP_DOWN_LOOP if expired => Some(CLIP_STAND_UP),
            CLIP_DOWN_LOOP | 44 if end => Some(c.clip),
            CLIP_SLEEP_START if end => Some(44),
            _ => None,
        }
    } else {
        None
    };
    if c.recovered {
        with_state(ctx, |s| s.control = c);
        if ctx.locally_owned() {
            if timed && !c.magnetic && slot < 96 {
                ctx.finish_timed_ailment();
            }
            ctx.resume_emc_at_state(EMC_COMBAT_STATE);
        }
        return true;
    }
    if let Some(clip) = next {
        c.clip = clip;
        c.elapsed = 0.;
        c.last = start as f32;
        c.stuck = 0.;
        with_state(ctx, |s| s.timeline = None);
        if ctx.entering_action() {
            let entry_blend = if clip == CLIP_FALL_DOWN { 6. } else { 4. };
            let seg = [MotionSegment {
                clip,
                markers: &[],
                transition: MotionSegment::ON_END,
            }];
            ctx.tick_motion_sequence_with(start, &seg, move |_, _| entry_blend, |_, _, _, _| {}, |_| {});
        } else {
            let blend = if entry {
                if clip == CLIP_FALL_DOWN { 6. } else { 4. }
            } else if matches!(clip, 28 | CLIP_DOWN_LOOP) {
                6.
            } else {
                2.
            };
            ctx.play_clip_blended(clip, start, blend);
        }
    } else if c.stuck >= 12. {
        c.stuck = 0.;
        ctx.play_clip_blended(c.clip, (sample.max(0.) + 1.).min(length - 2.) as u32, 1.);
    }
    ctx.set_motion_speed(1.);
    with_state(ctx, |s| s.control = c);
    true
}

fn save_fly_points(ctx: &MonsterContext<'_>, slot: u8) {
    let offsets = crate::arbiter_flight::offsets(slot);
    if offsets.is_empty() {
        return;
    }
    let mut points = [[0.; 3]; 3];
    for (i, offset) in offsets.iter().enumerate() {
        points[i] = ctx.world_offset(*offset);
    }
    with_state(ctx, |s| s.fly_points = points);
}

fn try_trigger_coop_direct(ctx: &MonsterContext<'_>, slot: u8) {
    if !ctx.locally_owned() {
        return;
    }
    let Some(points) = with_state(ctx, |s| {
        ((s.angry || slot == 139)
            && s.energy >= COOP_STRIKE_DIRECT_COST
            && (!s.ex_mode || (s.tactics.ex.chain == 0 && !s.orbs.pending())))
        .then_some(s.fly_points)
    })
    .flatten() else {
        return;
    };
    if arbiter_flies::command_fixed(slot, points) > 0 {
        with_state(ctx, |s| s.energy = (s.energy - COOP_STRIKE_DIRECT_COST).max(0.));
    }
}

fn ex_finisher(ctx: &MonsterContext<'_>) -> bool {
    with_state(ctx, |s| s.ex_mode && matches!(s.tactics.ex.chain, 164 | 165)).unwrap_or(false)
}
pub(super) fn raid_mode(ctx: &MonsterContext<'_>) -> (bool, bool) {
    with_state(ctx, |s| {
        (
            s.angry,
            matches!(ctx.current_action().slot, 157 | 164 | 165)
                || s.orbs.pending()
                || (s.tactics.ex.empowered && ctx.current_action().slot == 155)
                || matches!(s.tactics.ex.chain, 164 | 165),
        )
    })
    .unwrap_or_default()
}

fn detect_ex_mode(max_hp: u32) -> bool {
    if let Some(Scene::Quest(q)) = Scene::current() {
        return q.number() == EX_QUEST_NUMBER;
    }
    max_hp >= 19500
}

/// Apply either EX custom hitzone banks (`EX_BANK0`/`EX_BANK1` via verified `uEnemyStatus + 0x418`)
/// or standard DTT banks (`select_alternate_zones`) for G4 Normal (`ex_mode == false`).
fn apply_hitzone_bank(ctx: &mut MonsterContext<'_>, ex_mode: bool, angry: bool) {
    if !ex_mode {
        ctx.select_alternate_zones(8, angry);
        return;
    }
    let actor = ctx.actor_address();
    unsafe {
        let status = *((actor + 0x1428) as *const u32);
        if status == 0 {
            return;
        }
        let bank = if angry { &EX_BANK1 } else { &EX_BANK0 };
        for i in 0..8usize {
            *((status + 0x418 + (i as u32) * 4) as *mut u32) = bank[i].as_ptr() as u32;
        }
    }
}

/// Native MHGU monster camera shake (`camShakeJoint` `main + 0xc24d8(monster, joint, shake_id, 0)`).
/// Used by 625 vanilla monster call sites across MHGU for distance-attenuated full-arena roar & slam tremors.
fn trigger_monster_camera_shake(ctx: &MonsterContext<'_>, shake_id: u32) {
    if !ctx.in_active_area() {
        return;
    }
    let base = forge::mem::text_addr();
    unsafe {
        let shake_fn: unsafe extern "C" fn(u32, i32, u32, u32) =
            core::mem::transmute(base + CAM_SHAKE_JOINT_OFFSET);
        shake_fn(ctx.actor_address(), i32::from(port_u02::JOINT_HD00), shake_id, 0);
    }
}

fn trigger_roar_camera_shake(ctx: &MonsterContext<'_>) {
    trigger_monster_camera_shake(ctx, 9);
}

// OL howl visuals are on clip 24. Keep the native reaction, sound and shake.
fn raised_howl(ctx: &MonsterContext<'_>) {
    start_howl(ctx, 0.88);
    port_u02::SOUND.play_monster_at(ctx, port_u02::SE_ROAR_HVY, ctx.character().position());
}

#[inline(never)]
fn fire_roar(ctx: &mut MonsterContext<'_>, small: bool) {
    let pos = ctx.character().position();
    let row = if small { HDE_ROAR_LOW } else { HDE_ROAR_HIGH };
    let _ = ctx.world_attack_at(row, pos, 1.0, 0.0, 0.0);
    if ctx.in_active_area() {
        start_howl(ctx, if small { 0.82 } else { 1.2 });
        // Both ear-covering roars own the GU air wave and ground ring.
        let angles = [0, ctx.yaw(), 0];
        let gu = [
            transient(port_u02::FX_ROAR_AIR_S, Anchor::World(muzzle(ctx), angles[1])),
            transient(port_u02::FX_ROAR_GROUND, Anchor::World(contact(ctx, pos), angles[1])),
        ];
        with_state(ctx, |s| {
            s.gu_howl = gu;
            s.howl_left = 36.;
        });
        if small { trigger_monster_camera_shake(ctx, 5); }
        else { trigger_roar_camera_shake(ctx); }
    }
    let sound = if small { port_u02::SE_ROAR_LIT } else { port_u02::SE_ROAR_HVY };
    port_u02::SOUND.play_monster_at(ctx, sound, pos);
}

/// Shared clean exit from Stage 3 + Rage (used after 90s ThreatRoar AND after Supernova 157!).
fn finish_rage_and_revert_stage(ctx: &mut MonsterContext<'_>, reason: &str) {
    let mut need_zone_reset = false;
    let mut ex_mode = false;
    with_state(ctx, |s| {
        ex_mode = s.ex_mode;
        if s.angry || s.stage >= 2 {
            s.angry = false;
            s.angry_timer = 0.0;
            s.angry_dmg_accum = 0;
            s.angry_fly_kills = 0;
            s.pending_rage_exit = false;
            s.stage = s.pre_rage_stage;
            if s.zones_applied {
                s.zones_applied = false;
                need_zone_reset = true;
            }
        }
    });
    if ctx.locally_owned() {
        forge::log::prelude::info!("[arbiter-rage] exit={reason} ex={ex_mode}");
        ctx.end_enrage();
    }
    if need_zone_reset || ex_mode {
        apply_hitzone_bank(ctx, ex_mode, false);
    }
}

#[inline(never)]
fn tick_combat_action(ctx: &mut MonsterContext<'_>, slot: u8, angry: bool, spd: f32) {
    if matches!(slot, 163..=165) {
        // Hold the body still for the call or punish window. The clock is
        // independent of the idle/assembly clip and all enraged speed buffs.
        let entering = ctx.entering_action();
        if entering {
            ctx.close_attacks();
        }
        let elapsed = with_state(ctx, |s| {
            if entering {
                s.tactics.ex.timer = 0.;
            }
            s.tactics.ex.timer += scene_frames().clamp(0., 3.);
            s.tactics.ex.timer
        })
        .unwrap_or(200.);
        let done = match slot {
            163 => elapsed >= 192. || (elapsed >= 24. && !arbiter_flies::cross_active()),
            164 => elapsed >= 90.,
            _ => elapsed >= 120.,
        };
        let clip = if slot == 163 { CLIP_ANGRY } else { CLIP_IDLE };
        let seg = [MotionSegment {
            clip,
            markers: &[],
            transition: MotionSegment::ON_END,
        }];
        ctx.tick_motion_sequence_with(
            0,
            &seg,
            |_, _| 4.,
            |_, _, _, _| {},
            |c| c.play_clip_blended(clip, 0, 3.),
        );
        ctx.set_motion_speed(1.);
        if done && ctx.locally_owned() {
            ctx.schedule_emc();
        }
        return;
    }
    if matches!(slot, 160..=162) {
        // Diablos route scripts normally request burrowing actions. Use our
        // own grounded root-motion clips and keep the GU movement target.
        if ctx.entering_action() {
            ctx.close_attacks();
        }
        if ctx.locally_owned()
            && let Some(aim) = ctx.target_yaw()
        {
            let cur = Angle::from_units(ctx.yaw());
            let limit = (1200. * scene_frames().clamp(0., 3.)) as i32;
            ctx.set_yaw(cur.offset(i32::from(cur.delta_to(aim)).clamp(-limit, limit)));
        }
        let speed = match slot {
            160 => 0.86,
            161 => 1.18,
            _ => 0.75,
        };
        run_single_clip(ctx, CLIP_RUN, &[], speed, |_, _| {});
        return;
    }
    combat_contacts(ctx, slot, angry);
    // Freeze the OL ForwardPos coordinates before the attack translates or turns.
    if ctx.entering_action() && slot != 153 {
        save_fly_points(ctx, slot);
    }
    match slot {
        // ---- OPENING (3:128): engage, face hunter, low roar ----
        128 => {
            let started = with_state(ctx, |s| s.opening_roar_started).unwrap_or(false);
            if !started {
                let hunters = ctx.hunters_in_area();
                if let Some((hslot, _)) = live_target(ctx, &hunters) {
                    with_state(ctx, |s| {
                        s.opening_roar_started = true;
                        s.opening_done = true;
                    });
                    if ctx.locally_owned() {
                        ctx.track_hunter(hslot as u8);
                        ctx.engage_hunter(hslot as u8);
                        arbiter_flies::fill_to_count(ctx, OPENING_ARBITER_FLIES);
                        if arbiter_flies::alive_count() >= OPENING_ARBITER_FLIES {
                            with_state(ctx, |s| s.opening_flies_filled = true);
                        }
                    }
                    ctx.restart_motion_sequence();
                } else {
                    // No hunter in Area 1 yet: wait quietly in idle pose!
                    let seg = [MotionSegment {
                        clip: CLIP_IDLE,
                        markers: &[],
                        transition: MotionSegment::ON_END,
                    }];
                    ctx.tick_motion_sequence_with(
                        0,
                        &seg,
                        |_, _| 5.0,
                        |_, _, _, _| {},
                        |ctx| {
                            ctx.restart_motion_sequence();
                        },
                    );
                    ctx.set_motion_speed(1.0);
                    return;
                }
            }
            let sample = ctx.character().motion_sample();
            if sample.is_finite() && sample < 70.0 {
                steer_toward_target(ctx, 1100);
            }
            run_single_clip(ctx, CLIP_FORMATION_A, &[72, 82, 92], 1.0, |ctx, m| {
                if m == 72 {
                    fire_roar(ctx, true);
                }
            });
        }
        // ---- DISPATCH (3:129): Rage Exit / Stage-3 Rage Morph+Roar / 50% HP Roar Refresh / Turn -> else immediate schedule_emc into 3:146! ----
        129 => {
            if ctx.entering_action() {
                let mode = select_dispatch(ctx);
                if mode == DispatchMode::None {
                    ctx.schedule_emc();
                    return;
                }
            }
            let mode = with_state(ctx, |s| s.dispatch).unwrap_or(DispatchMode::None);
            match mode {
                DispatchMode::None => {
                    ctx.schedule_emc();
                }
                // Item 12: Stage-3 Transform (CLIP_ASSEMBLE) -> chained seamlessly into Rearing High Roar (CLIP_FORMATION_A with OL VFX)!
                DispatchMode::MorphAngry => {
                    let segs = [
                        MotionSegment {
                            clip: CLIP_ASSEMBLE,
                            markers: &[330],
                            transition: 410,
                        },
                        MotionSegment {
                            clip: CLIP_FORMATION_A,
                            markers: &[72, 82, 92],
                            transition: MotionSegment::ON_END,
                        },
                    ];
                    let mut done = false;
                    ctx.tick_motion_sequence_with(
                        0,
                        &segs,
                        |ctx, clip| {
                            with_state(ctx, |s| s.active_seq_clip = clip);
                            5.0
                        },
                        |ctx, clip, m, _| {
                            if clip == CLIP_ASSEMBLE && m == 330 {
                                with_state(ctx, |s| s.stage = 2);
                                arbiter_flies::summon_one_up_to(ctx, arbiter_flies::MAX_ARBITER_FLIES);
                            } else if clip == CLIP_FORMATION_A && m == 72 {
                                fire_roar(ctx, false);
                                with_state(ctx, |s| {
                                    s.angry = true;
                                    s.stage = 2;
                                    s.angry_timer = ANGRY_DURATION_FRAMES;
                                    s.angry_dmg_accum = 0;
                                    s.angry_fly_kills = 0;
                                    let ex = s.ex_mode;
                                    s.tactics.after_morph(ex);
                                });
                                if ctx.locally_owned() {
                                    ctx.start_enrage(ANGRY_DURATION_FRAMES);
                                }
                            }
                        },
                        |ctx| {
                            done = true;
                            with_state(ctx, |s| s.dispatch = DispatchMode::None);
                            ctx.schedule_emc();
                        },
                    );
                    if !done {
                        let cur_clip = with_state(ctx, |s| s.active_seq_clip).unwrap_or(CLIP_ASSEMBLE);
                        emit_clip_timeline(ctx, cur_clip);
                        let sample = ctx.character().motion_sample();
                        if cur_clip == CLIP_FORMATION_A {
                            if sample.is_finite() && sample < 70.0 {
                                steer_toward_target(ctx, 750);
                            }
                            if ctx.locally_owned() && sample.is_finite() && sample >= 226.0 {
                                with_state(ctx, |s| s.dispatch = DispatchMode::None);
                                ctx.schedule_emc();
                                return;
                            }
                            ctx.set_motion_speed(1.05);
                        } else {
                            ctx.set_motion_speed(1.25);
                        }
                    }
                }
                // Item 13: Already enraged at 50% HP -> play Rearing High Roar only & refresh 90s duration!
                DispatchMode::RoarRefresh => {
                    let sample = ctx.character().motion_sample();
                    if !ctx.entering_action() && sample.is_finite() && sample < 70.0 {
                        steer_toward_target(ctx, 800);
                    }
                    run_single_clip_with_finish(
                        ctx,
                        CLIP_FORMATION_A,
                        &[72, 82, 92],
                        1.05,
                        true,
                        |ctx, m| {
                            if m == 72 {
                                fire_roar(ctx, false);
                                with_state(ctx, |s| {
                                    s.angry = true;
                                    s.stage = 2;
                                    s.angry_timer = ANGRY_DURATION_FRAMES;
                                });
                                if ctx.locally_owned() {
                                    ctx.extend_enrage(ANGRY_DURATION_FRAMES);
                                }
                            }
                        },
                        |ctx| {
                            with_state(ctx, |s| s.dispatch = DispatchMode::None);
                        },
                    );
                }
                // Item 12: After 90s -> fixed ThreatRoar (CLIP_ROAR) -> exit Rage AND revert Stage 3!
                DispatchMode::ExitAngry => {
                    run_single_clip_with_finish(
                        ctx,
                        CLIP_ROAR,
                        &[11],
                        1.0,
                        true,
                        |ctx, m| {
                            if m == 11 {
                                start_howl(ctx, 0.78);
                                port_u02::SOUND.play_monster_at(
                                    ctx,
                                    port_u02::SE_ROAR_LIT,
                                    ctx.character().position(),
                                );
                            }
                        },
                        |ctx| {
                            with_state(ctx, |s| s.dispatch = DispatchMode::None);
                            finish_rage_and_revert_stage(ctx, "timer");
                        },
                    );
                }
                // Item 9: Turn clip uses authentic MHOL yaw curve (`apply_curve_yaw`) + gentle tracking (NO double-turn!)
                DispatchMode::Turn { clip, target_yaw } => {
                    let sample = ctx.character().motion_sample();
                    if !ctx.entering_action() && ctx.locally_owned() && sample.is_finite() && sample > 30.0 {
                        let cur = Angle::from_units(ctx.yaw());
                        let delta = target_pos_and_bearing(ctx)
                            .map(|(_, b, _)| b)
                            .unwrap_or_else(|| cur.delta_to(target_yaw));
                        let limit = (360. * scene_frames().clamp(0., 3.)) as i32;
                        // Only correct the residual after the remaining authored yaw.
                        let remaining =
                            port_u02::clip_yaw_delta(clip, 1000.) - port_u02::clip_yaw_delta(clip, sample);
                        let fine = i32::from(delta.wrapping_sub(remaining as i16)).clamp(-limit, limit);
                        ctx.set_yaw(cur.offset(fine));
                    }
                    run_single_clip_with_finish(
                        ctx,
                        clip,
                        &[],
                        spd,
                        true,
                        |_, _| {},
                        |ctx| {
                            with_state(ctx, |s| s.dispatch = DispatchMode::None);
                        },
                    );
                }
            }
        }
        // ---- RIGHT / LEFT CLAW (5% / 5% / 0%) ----
        131 | 132 => {
            let clip = if slot == 131 {
                CLIP_RIGHT_CLAW
            } else {
                CLIP_LEFT_CLAW
            };
            run_single_clip(ctx, clip, &[6], spd, |ctx, _| try_trigger_coop_direct(ctx, slot));
        }
        // ---- BACK TAIL (two segments, one continuous contact) (5% / 5% / 0%) ----
        133 => {
            let segs = [
                MotionSegment {
                    clip: CLIP_BACK_TAIL_1,
                    markers: &[],
                    transition: 78,
                },
                MotionSegment {
                    clip: CLIP_BACK_TAIL_2,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                },
            ];
            let mut done = false;
            ctx.tick_motion_sequence_with(
                0,
                &segs,
                |ctx, clip| {
                    with_state(ctx, |s| s.active_seq_clip = clip);
                    5.0
                },
                |_, _, _, _| {},
                |ctx| {
                    ctx.close_attacks();
                    done = true;
                    ctx.schedule_emc();
                },
            );
            if !done {
                let cur_clip = with_state(ctx, |s| s.active_seq_clip).unwrap_or(CLIP_BACK_TAIL_1);
                emit_clip_timeline(ctx, cur_clip);
                apply_curve_yaw(ctx, cur_clip);
                let sample = ctx.character().motion_sample();
                if cur_clip == CLIP_BACK_TAIL_2 && ctx.locally_owned() && sample.is_finite() && sample >= 98.0
                {
                    ctx.close_attacks();
                    ctx.schedule_emc();
                    return;
                }
                ctx.set_motion_speed(spd);
            }
        }
        // ---- SIDE FLING L / R (5% / 5% / 0%) ----
        134 | 135 => {
            let clip = if slot == 134 {
                CLIP_SIDE_FLING_L
            } else {
                CLIP_SIDE_FLING_R
            };
            run_single_clip(ctx, clip, &[6], spd, |ctx, _| try_trigger_coop_direct(ctx, slot));
        }
        136 => run_single_clip(ctx, CLIP_CIRCULAR_SLASH, &[60], spd, |ctx, _| {
            try_trigger_coop_direct(ctx, slot)
        }),
        137 => run_single_clip(ctx, CLIP_RUSH_DRIFT, &[], spd, |_, _| {}),
        // ---- RUSH THUMP CHANGE (10% / 10% / 0%) ----
        138 => {
            pursuit(ctx, false);
            run_single_clip(ctx, CLIP_RUSH_THUMP_CHANGE, &[33], spd, |ctx, _| {
                if ctx.in_active_area() {
                    emit_fx_joint(ctx, port_u02::FX_RUSH_GLOW, 6);
                }
            });
        }
        // ---- JUMP PRESSURE (15% / 15% / 0%) ----
        139 => {
            pursuit(ctx, true);
            run_single_clip(ctx, CLIP_JUMP_PRESSURE, &[60, 213], spd, |ctx, m| {
                if m == 60 {
                    try_trigger_coop_direct(ctx, slot);
                    return;
                }
                if m == 213 {
                    let pos = ctx.character().position();
                    let _ = ctx.world_attack_at(HDE_JUMP_SLAM, pos, 1.0, 0.0, 0.0);
                    let _ = ctx.world_attack_at(HDE_TREMOR, pos, 1., 0., 0.);
                    port_u02::SOUND.play_monster_at(ctx, port_u02::SE_LANDING, pos);
                }
            });
        }
        // ---- 群蝶锁定齐射 ButterflyStrike (0% / 0% / 15%) ----
        141 => {
            // Assemble_Call_Strike 45%..62.08% then AssembleEnd, same CAF.
            let seg = [MotionSegment {
                clip: CLIP_ASSEMBLE,
                markers: &[251, 330, 338, 533],
                transition: MotionSegment::ON_END,
            }];
            ctx.tick_motion_sequence_with(
                245,
                &seg,
                |_, _| 5.,
                |ctx, _, m, _| {
                    if ctx.in_active_area() && m == 251 {
                        for b in [9, 16, 45] {
                            emit_fx_joint(ctx, port_u02::FX_GATHER_SMOKE, b);
                        }
                    }
                    if ctx.in_active_area() && m == 330 {
                        for b in [16, 0, 9] {
                            emit_fx_joint(ctx, port_u02::FX_GATHER_BODY, b);
                        }
                    }
                    if m == 338 {
                        if ctx.in_active_area() {
                            emit_fx_world(port_u02::FX_GATHER_WAVE, muzzle(ctx), ctx.yaw());
                            emit_fx_world(port_u02::FX_GATHER_FLASH, ctx.character().position(), ctx.yaw());
                        }
                        if ctx.in_active_area() { start_howl(ctx, 0.95); }
                        // P43 pays the command cost on selection. The current flock still handles targeting.
                        arbiter_flies::command_lockon_salvo(ctx);
                        port_u02::SOUND.play_monster_at(
                            ctx,
                            port_u02::SE_ROAR_LIT,
                            ctx.character().position(),
                        );
                    } else if m == 533 && ctx.locally_owned() {
                        ctx.schedule_emc();
                    }
                },
                |ctx| ctx.schedule_emc(),
            );
            ctx.set_motion_speed(spd);
        }
        // ---- 觉醒能量补蝶 AwakenReplenish (0% / 0% / 15%) ----
        142 => {
            run_single_clip(ctx, CLIP_ANGRY, &[42, 50, 76], spd, |ctx, m| {
                if m == 50 {
                    raised_howl(ctx);
                }
                if m == 42 || m == 76 {
                    arbiter_flies::summon_one_up_to(ctx, arbiter_flies::MAX_ARBITER_FLIES);
                    if ctx.in_active_area() {
                        emit_fx_world(port_u02::FX_ASSEMBLE_FLY, ctx.character().position(), ctx.yaw());
                    }
                }
            });
        }
        // ---- APPROACH ----
        143 => {
            steer_toward_target(ctx, 850);
            if !ctx.entering_action()
                && ctx.locally_owned()
                && (ctx.character().motion_sample() >= 40.
                    || target_pos_and_bearing(ctx).is_none_or(|(_, _, dist)| dist < 1050.))
            {
                ctx.close_attacks();
                ctx.schedule_emc();
                return;
            }
            run_single_clip(ctx, CLIP_RUN, &[], spd, |_, _| {});
        }
        // ---- DASH 龙车 (5% / 5% / 0%, Item 6: sit-down 坐倒 reduced dmg + Item 9: full drift curve yaw!) ----
        144 => {
            if ctx.entering_action() {
                with_state(ctx, |s| {
                    s.prev_curve_yaw = 0;
                    s.prev_curve_clip = CLIP_DASH_START;
                });
            }
            let segs = [
                MotionSegment {
                    clip: CLIP_DASH_START,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                },
                MotionSegment {
                    clip: CLIP_DASH_LOOP,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                },
                MotionSegment {
                    clip: CLIP_RUSH_DRIFT,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                },
            ];
            let mut done = false;
            ctx.tick_motion_sequence_with(
                0,
                &segs,
                |ctx, clip| {
                    with_state(ctx, |s| s.active_seq_clip = clip);
                    4.0
                },
                |_, _, _, _| {},
                |ctx| {
                    ctx.close_attacks();
                    done = true;
                    ctx.schedule_emc();
                },
            );
            if !done {
                let cur_clip = with_state(ctx, |s| s.active_seq_clip).unwrap_or(CLIP_DASH_START);
                emit_clip_timeline(ctx, cur_clip);
                if cur_clip == CLIP_DASH_START {
                    steer_toward_target(ctx, 850);
                } else if cur_clip == CLIP_DASH_LOOP {
                    steer_toward_target(ctx, 106);
                } else if cur_clip == CLIP_RUSH_DRIFT {
                    apply_curve_yaw(ctx, cur_clip);
                    let sample = ctx.character().motion_sample();
                    if ctx.locally_owned() && sample.is_finite() && sample >= 118.0 {
                        ctx.close_attacks();
                        ctx.schedule_emc();
                        return;
                    }
                }
                ctx.set_motion_speed(spd);
            }
        }
        // ---- CIRCLE AROUND L / R (0/0/0) ----
        145 => {
            let clip = with_state(ctx, |s| s.circle_clip).unwrap_or(CLIP_CIRCLE_L);
            run_single_clip(ctx, clip, &[], spd, |_, _| {});
        }
        // ---- IDLE PAUSE (fallback only, short) ----
        147 => {
            run_single_clip(ctx, CLIP_BACK_WALK, &[], spd, |_, _| {});
        }
        // ---- SIDE HOP / JUMP TURN L/R (0/0/0) ----
        148 => {
            let clip = with_state(ctx, |s| s.side_hop_clip).unwrap_or(CLIP_SIDE_HOP_L);
            run_single_clip(ctx, clip, &[], spd, |_, _| {});
        }
        // ---- BACK BITE 回头咬 (5% / 5% / 0%) ----
        149 => {
            run_single_clip(ctx, CLIP_BACK_BITE, &[], spd, |_, _| {});
        }
        // ---- THREAT ROAR 威吓 (0/0/0) ----
        150 => {
            run_single_clip(ctx, CLIP_ROAR, &[11], 1.0, |ctx, m| {
                if m == 11 {
                    start_howl(ctx, 0.78);
                    port_u02::SOUND.play_monster_at(ctx, port_u02::SE_ROAR_LIT, ctx.character().position());
                }
            });
        }
        // ---- HEAVY FORWARD 重前冲撕咬 (10% / 10% / 0%) ----
        151 => {
            let sample = ctx.character().motion_sample();
            if !ctx.entering_action() && sample.is_finite() && sample < 59.0 && !ex_finisher(ctx) {
                steer_toward_target(ctx, 750);
            }
            let clip = if angry {
                CLIP_HEAVY_FORWARD_A
            } else {
                CLIP_HEAVY_FORWARD
            };
            run_single_clip(ctx, clip, &[], spd, |_, _| {});
        }
        // ---- ROUND ATTACK 灭星大回旋斩 (15% / 15% / 0% + Item 11: 5x GU Great Sword Wide-Slash ground wind at finish!) ----
        152 => {
            let sample = ctx.character().motion_sample();
            if !ctx.entering_action() && sample.is_finite() && sample < 36.0 && !ex_finisher(ctx) {
                steer_toward_target(ctx, 650);
            }
            run_single_clip(ctx, CLIP_ROUND_ATTACK, &[42], spd, |ctx, _| {
                try_trigger_coop_direct(ctx, slot)
            });
        }
        // ---- TAIL ATTACK 灭星尾砸 (15% / 15% / 0% + Item 7: exact post-backflip ground-slam hitbox at f60=108..127, impact at 112!) ----
        153 => {
            let sample = ctx.character().motion_sample();
            // TL04 crosses the rear axis at frames 112..114. The OL
            // TailAttackStart aims a rear strike, not a forward bite.
            if ctx.locally_owned()
                && !ctx.entering_action()
                && sample.is_finite()
                && sample < 38.
                && let Some((_, bearing, _)) = target_pos_and_bearing(ctx)
            {
                let max = (127. * scene_frames().clamp(0., 3.)) as i32;
                let delta = i32::from(bearing.wrapping_sub(30948)).clamp(-max, max);
                ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(delta));
            }
            run_single_clip(ctx, CLIP_TAIL_ATTACK, &[32, 112], spd, |ctx, m| {
                if m == 32 {
                    save_fly_points(ctx, slot);
                    try_trigger_coop_direct(ctx, slot);
                    return;
                }
                if m == 112 && !ctx.tail_detached() {
                    let impact = ctx
                        .character()
                        .joint_position(port_u02::JOINT_TAIL as u16)
                        .unwrap_or_else(|| ctx.world_offset([0.0, 20.0, -800.0]));
                    let impact = contact(ctx, impact);
                    if ctx.in_active_area() {
                        let scale = if ctx.tail_detached() { 0.75 } else { 1. };
                        unsafe {
                            port_u02::EFFECTS.emit(
                                port_u02::FX_TAIL_FX,
                                Anchor::ScaledWorld {
                                    position: impact,
                                    angles: [0, ctx.yaw(), 0],
                                    scale,
                                },
                            );
                        }
                        emit_fx_world(port_u02::FX_TAIL_WAVE, impact, ctx.yaw());
                    }
                    port_u02::SOUND.play_monster_at(ctx, port_u02::SE_LANDING, impact);
                }
            });
        }
        // ---- JUMP FORWARD 前跃突进 (5% / 5% / 0%) ----
        154 => {
            let sample = ctx.character().motion_sample();
            if !ctx.entering_action() && sample.is_finite() && sample < 24.0 && !ex_finisher(ctx) {
                steer_toward_target(ctx, 900);
            }
            run_single_clip(ctx, CLIP_JUMP_FORWARD, &[], spd, |_, _| {});
        }
        // ---- TRIPLE SHOOT 三向龙玉 ----
        155 => {
            let sample = ctx.character().motion_sample();
            if !ctx.entering_action() && sample.is_finite() && sample < 96.0 {
                steer_toward_target(ctx, 550);
            }
            // The head dips quickly at 141. Resolve HD02 at the marker even
            // when a 30 Hz update or speed multiplier skips the exact stamp.
            let mouth = muzzle(ctx);
            let entering = ctx.entering_action();
            let previous = with_state(ctx, |s| {
                let current = (!entering && sample.is_finite()).then_some((sample, mouth));
                core::mem::replace(&mut s.shot_sample, current)
            })
            .flatten();
            run_single_clip(ctx, CLIP_TRIPLE_SHOOT, &[108, 141, 189], spd, |ctx, m| {
                let mut origin = mouth;
                if let Some((last, pos)) = previous
                    && last < m as f32
                    && sample > m as f32
                    && sample - last <= 8.
                {
                    let t = (m as f32 - last) / (sample - last);
                    origin = core::array::from_fn(|i| pos[i] + t * (mouth[i] - pos[i]));
                }
                let yaw = ctx.yaw();
                with_state(ctx, |s| s.orbs.spawn_triple_orb(origin, yaw, m));
                port_u02::SOUND.play_monster_at(ctx, port_u02::SE_FIRE_ATK, origin);
            });
        }
        // ---- DRAGON BREATH 龙属性吐息 (0% / 0% / 30% — Dragonblight!) ----
        156 => {
            let sample = ctx.character().motion_sample();
            if !ctx.entering_action() && sample.is_finite() && sample < 76.0 {
                steer_toward_target(ctx, 600);
            }
            let live = !ctx.entering_action() && (112.5..183.).contains(&sample) && ctx.in_active_area();
            update_breath_hits(ctx, live);
            run_single_clip(ctx, CLIP_BLOW, &[], spd, |_, _| {});
        }
        // ---- EXPLODE FULL 灭星大爆炸 (0% / 0% / 50% — ends Stage 3 & Rage; in EX mode: 2.8s interruptible charge + butterfly gather!) ----
        157 => {
            let ex_mode = with_state(ctx, |s| s.ex_mode).unwrap_or(false);
            if ctx.entering_action() {
                with_state(ctx, |s| s.supernova_fly_kills = 0);
                if ex_mode {
                    arbiter_flies::command_supernova_gather(ctx.character().position());
                }
            }
            let sample = ctx.character().motion_sample();
            let clip_spd = if ex_mode && sample.is_finite() && sample < 180.0 {
                spd * 0.65 // EX #2: ~2.8s interruptible charge window!
            } else {
                spd
            };
            run_single_clip_with_finish(
                ctx,
                CLIP_EXPLODE,
                &[184],
                clip_spd,
                true,
                |ctx, m| {
                    let pos = ctx.character().position();
                    if m == 184 {
                        with_state(ctx, |s| s.charge = Default::default());
                        arbiter_flies::release_supernova_gather();
                        if ctx.in_active_area() {
                            trigger_roar_camera_shake(ctx);
                        }
                        port_u02::SOUND.play_monster_at(ctx, port_u02::SE_BOOM, pos);
                    }
                },
                |ctx| {
                    arbiter_flies::release_supernova_gather();
                    finish_rage_and_revert_stage(ctx, "nova_complete");
                },
            );
        }
        // ---- 群蝶定点轰炸 ButterflyStrikePoint (0% / 0% / 15%) ----
        158 => {
            // AssaultStart ends at 0.8277334 seconds of em013_32.
            run_single_clip(ctx, CLIP_ANGRY, &[50], spd, |ctx, _| {
                if ctx.locally_owned()
                    && let Some(points) = with_state(ctx, |s| s.fly_points)
                {
                    arbiter_flies::command_fixed(158, points);
                }
                raised_howl(ctx);
            });
        }
        // ---- BACK WALK 后退步 (0/0/0) ----
        159 => {
            run_single_clip(ctx, CLIP_BACK_WALK, &[], spd, |_, _| {});
        }
        _ => {
            run_single_clip(ctx, CLIP_IDLE, &[], 1.0, |_, _| {});
        }
    }
}

fn corpse_status(ctx: &MonsterContext<'_>, settled: bool) -> i32 {
    unsafe {
        let actor = ctx.actor_address() as *mut u8;
        if settled {
            let flags = actor.add(0x1404).cast::<u32>();
            flags.write_unaligned(flags.read_unaligned() | 6);
        }
        let status = actor.add(5160).cast::<*const u8>().read_unaligned();
        status.add(23864).cast::<i32>().read_unaligned()
    }
}

fn tick_arbiter_slain(ctx: &mut MonsterContext<'_>, slot: u8) {
    let sample = ctx.character().motion_sample();
    let point = corpse_status(ctx, false);
    let Some((start, settled, finish, point_seen)) = with_state(ctx, |state| {
        state.orbs.clear(ctx);
        state.charge = Default::default();
        state.breath = Default::default();
        state.mantle = Default::default();
        let d = &mut state.death;
        let first = !d.started;
        d.started = true;
        d.point_seen |= point != -1;
        let land = !first && !d.landed && sample >= 390.0;
        d.landed |= land;
        let fin = !first && !d.finished && sample >= port_u02::DEATH_END - 1.0;
        d.finished |= fin;
        (first, d.landed, fin, d.point_seen)
    }) else {
        return;
    };
    emit_clip_timeline(ctx, CLIP_DIE);
    if start {
        ctx.close_attacks();
        ctx.play_clip_blended(CLIP_DIE, 0, 6.0);
        ctx.set_motion_speed(1.0);
        return;
    }
    if settled {
        corpse_status(ctx, true);
    }
    if !point_seen {
        ctx.finish_slain_motion();
    }
    if finish {
        if slot == 0 && !point_seen && corpse_status(ctx, false) == -1 {
            unsafe {
                let actor = ctx.actor_address();
                let methods = (actor as *const *const usize).read_unaligned();
                let body_point: unsafe extern "C" fn(u32) = core::mem::transmute(*methods.add(1056 / 4));
                body_point(actor);
            }
        }
        let handle = corpse_status(ctx, false);
        with_state(ctx, |s| s.death.point_seen |= handle != -1);
    }
}

fn maintain_recognition(ctx: &MonsterContext<'_>, slot: u8) {
    let actor = ctx.actor_address();
    unsafe {
        let status = ((actor + 5160) as *const u32).read();
        if status == 0 {
            return;
        }
        let remaining = ((status + 712 + u32::from(slot) * 4) as *const f32).read();
        if remaining > 60.0 || ((actor + 30184) as *const u32).read() == 0 {
            return;
        }
        let base = forge::mem::text_addr();
        let row: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(base + 0x71304);
        let renew: unsafe extern "C" fn(u32, u32) = core::mem::transmute(base + 0xc4194);
        if row(actor) != 0 {
            renew(actor, u32::from(slot));
        }
    }
}

fn refresh_engagement(ctx: &mut MonsterContext<'_>) {
    if !ctx.locally_owned() || ctx.health().0 == 0 {
        return;
    }
    let area = ctx.character().area();
    let detected = ctx.detected_hunters();
    let hunters = ctx.hunters_in_area();
    let Some((slot, _)) = live_target(ctx, &hunters) else {
        with_state(ctx, |s| s.engaged_area = None);
        return;
    };
    for (i, hunter) in hunters.iter().enumerate() {
        if detected & (1 << i) != 0 && hunter.is_some() {
            maintain_recognition(ctx, i as u8);
        }
    }
    if ctx.primary_hunter() != Some(slot as u8) {
        ctx.track_hunter(slot as u8);
    }
    let battle_phase = unsafe {
        let status = *((ctx.actor_address() + 0x1428) as *const u32);
        if status != 0 {
            *((status + 0x2c0) as *const u32)
        } else {
            0
        }
    };
    let need_engage =
        detected == 0 || battle_phase != 1 || with_state(ctx, |s| s.engaged_area != Some(area)) == Some(true);
    if need_engage {
        ctx.track_hunter(slot as u8);
        ctx.engage_hunter(slot as u8);
    }
    if detected != 0 || ctx.detected_hunters() != 0 {
        with_state(ctx, |s| s.engaged_area = Some(area));
    }
}

include!("arbiter_parts.rs");

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    arbiter_flies::drain_pending_removals();
    arbiter_gauge::tick_pending_drains();

    let (hp, max_hp) = ctx.health();
    let broken = update_parts(ctx);
    if hp == 0 || !ride_action(action) {
        clear_ride(ctx);
    }
    if (hp == 0 || action != ActionId::new(3, 156) || ctx.entering_action())
        && with_state(ctx, |s| s.jet_ids.iter().any(Option::is_some)).unwrap_or(false)
    {
        update_breath_hits(ctx, false);
    }
    let cancel_howl = hp == 0
        || action.group != 3
        || ctx.entering_action()
        || !ctx.in_active_area()
        || with_state(ctx, |s| s.last_action != action).unwrap_or(true);
    tick_howl(ctx, scene_frames().clamp(0., 3.), cancel_howl);
    if action.group != 3 || hp == 0 || ctx.locally_owned() || ctx.network_controller().is_none() {
        with_state(ctx, |s| s.replica.release_guest());
    }
    if hp == 0 || action.group == 11 {
        arbiter_flies::release_supernova_gather();
        arbiter_flies::sync_boss_state(ctx, 0, false, false);
        apply_stage_visibility(ctx, 2, true, false);
        tick_arbiter_slain(ctx, action.slot);
        return;
    }

    // One-shot EX Mode detection (`q10011400` 【超特】灭星龙 vs G4 Normal `q10011399`)
    let (ex_mode, ex_just_inited) = with_state(ctx, |s| {
        if !s.ex_initialized {
            s.ex_initialized = true;
            s.ex_mode = detect_ex_mode(max_hp);
            if s.ex_mode {
                // EX #4: 1.5x stagger thresholds (Head = 600)
                s.stagger.base_thresholds = EX_PART_BASE_THRESHOLDS;
            }
            (s.ex_mode, true)
        } else {
            (s.ex_mode, false)
        }
    })
    .unwrap_or((false, false));

    if ex_just_inited && ex_mode {
        apply_hitzone_bank(ctx, true, false);
    }

    // During a transfer, GU slot zero holds the exit waypoint. Re-selecting
    // a hunter here makes the dragon turn back before it reaches the exit.
    if !is_high_cc(action) && !(action.group == 3 && matches!(action.slot, 160..=162)) && ctx.emc_table() != 2
    {
        refresh_engagement(ctx);
    }

    // Guarantee opening butterflies fixed at 3 once hunters enter the spawn area!
    let need_fill = with_state(ctx, |s| !s.opening_flies_filled && s.opening_roar_started).unwrap_or(false);
    if need_fill && ctx.locally_owned() && ctx.hunters_in_area().iter().any(Option::is_some) {
        arbiter_flies::fill_to_count(ctx, OPENING_ARBITER_FLIES);
        if arbiter_flies::alive_count() >= OPENING_ARBITER_FLIES {
            with_state(ctx, |s| s.opening_flies_filled = true);
        }
    }

    let dt = scene_frames().clamp(0.0, 3.0);
    let alive_flies = arbiter_flies::animation_count(ctx);
    let fly_kills = if ctx.locally_owned() {
        arbiter_flies::take_player_kills()
    } else {
        0
    };

    // Drain any confirmed Hunter Art siphon credits -> add energy + spawn visual homing orb!
    let actor_addr = ctx.actor_address();
    arbiter_gauge::drain_siphon_credits(actor_addr, |credit| {
        with_state(ctx, |s| {
            s.energy = (s.energy + credit.gain_pct).clamp(0.0, 100.0);
            s.orbs.spawn_siphon_orb(credit.victim_pos);
        });
    });

    let intercepted = ex_mode && ctx.locally_owned() && arbiter_flies::take_intercept();
    for (amount, pos) in arbiter_flies::take_returns().into_iter().flatten() {
        with_state(ctx, |s| {
            if s.ex_mode && amount > 0. {
                s.tactics.ex.delivered();
            }
            s.energy = (s.energy + amount).min(100.);
            s.orbs.spawn_siphon_orb(pos);
        });
    }
    // Update Rage triggers, passive EX energy siphon, EX Supernova overload check, Stage visibility, and hitzone bank!
    let sample = ctx.character().motion_sample();
    let in_air = compute_is_airborne(action, sample);
    let in_supernova_charge = action == ActionId::new(3, 157) && sample.is_finite() && sample < 182.0;
    if !in_supernova_charge {
        arbiter_flies::release_supernova_gather();
    }
    let (stage, angry, sync_zones, hp50_replenish, keep_native_enrage, overload_interrupt) =
        with_state(ctx, |s| {
            if s.ex_mode {
                s.tactics.ex.advance(dt, hp as u32, max_hp as u32);
                if intercepted {
                    s.tactics.ex.deliveries = 0;
                    if s.tactics.ex.chain == 163 {
                        s.tactics.ex.chain = 0;
                    }
                }
                if action.group != 3 || matches!(action.slot, 157 | 160..=162) {
                    s.tactics.interrupt_ex();
                    s.orbs.disarm();
                }
            }
            if s.last_action.group == 10 && action.group != 10 && s.active_stagger_kind.is_some() {
                s.active_stagger_kind = None;
                s.stagger.finish_reaction();
            }
            if s.last_action != action || ctx.entering_action() {
                s.timeline = None;
                s.reaction_age = 0.;
                s.charge = Default::default();
                s.nova_rim = Default::default();
                s.breath = Default::default();
                s.mantle = Default::default();
            }
            s.last_action = action;
            if action.group != 10 {
                s.control = ControlState::default();
                s.in_air = in_air;
            }
            s.alive_flies_cached = alive_flies;

            // EX #2: Passive butterfly energy siphon (+0.25%/s per alive butterfly -> +1.25%/s at 5 flies)
            if s.ex_mode && alive_flies > 0 && s.opening_roar_started {
                s.energy = (s.energy + (alive_flies as f32) * 0.25 * (dt / 60.0)).clamp(0.0, 100.0);
            }

            // EX #2: Supernova (157) Interruptible Mechanic Check!
            // During slow charge (sample < 182): slaying >= 2 butterflies OR triggering any part stagger -> Overload Interrupt!
            let mut overload = None;
            if s.ex_mode && in_supernova_charge {
                if fly_kills > 0 {
                    s.supernova_fly_kills = s.supernova_fly_kills.saturating_add(fly_kills);
                }
                if s.supernova_fly_kills >= 2 || s.stagger.pending_trigger.is_some() {
                    overload = Some(
                        match (s.supernova_fly_kills >= 2, s.stagger.pending_trigger.is_some()) {
                            (true, true) => "nova_flies_and_stagger",
                            (true, _) => "nova_flies",
                            _ => "nova_stagger",
                        },
                    );
                    s.supernova_fly_kills = 0;
                    s.energy = 0.0;
                    s.stagger.pending_trigger = None;
                    s.active_stagger_kind = Some(StaggerKind::Large);
                }
            }

            // Non-enraged kill of 3 Arbiter Butterflies immediately triggers Rage!
            if !s.angry && !s.pending_angry && fly_kills > 0 {
                s.angry_fly_kills = s.angry_fly_kills.saturating_add(fly_kills);
                if s.angry_fly_kills >= ANGRY_FLY_KILL_THRESHOLD {
                    s.angry_fly_kills = 0;
                    s.pending_angry = true;
                }
            }

            // One-shot 50% HP forced Rage (or Roar-only + 90s refresh if already enraged) + 3 butterflies!
            let mut replenish_50 = false;
            if !s.hp50_triggered && max_hp > 0 && hp * 2 <= max_hp {
                s.hp50_triggered = true;
                replenish_50 = true;
                if s.ex_mode && s.energy < 50.0 {
                    // EX #2: 50% HP forced Rage guarantees >= 50% energy without bypassing the nova guard.
                    s.energy = 50.0;
                }
                if s.angry {
                    s.angry_timer = ANGRY_DURATION_FRAMES;
                    s.pending_rage_exit = false;
                    s.pending_hp50_roar = true;
                } else {
                    s.pending_angry = true;
                }
            }

            // 90s Rage countdown -> fixed ThreatRoar exit & de-transform!
            if s.angry && !s.pending_rage_exit && s.dispatch != DispatchMode::ExitAngry {
                s.tactics.advance_rage(dt);
                s.angry_timer = (s.angry_timer - dt).max(0.0);
                if s.angry_timer <= 0.0 {
                    s.pending_rage_exit = true;
                }
            } else if !s.angry && max_hp > 0 && hp * 100 / max_hp <= 75 && s.stage == 0 {
                s.stage = 1;
                s.pre_rage_stage = 1;
            }
            let sync = s.zones_applied != s.angry;
            if sync {
                s.zones_applied = s.angry;
            }
            let keep_enrage = s.angry && !s.pending_rage_exit && s.dispatch != DispatchMode::ExitAngry;
            (s.stage, s.angry, sync, replenish_50, keep_enrage, overload)
        })
        .unwrap_or((0, false, false, false, false, None));

    if let Some(reason) = overload_interrupt
        && ctx.locally_owned()
    {
        arbiter_flies::release_supernova_gather();
        ctx.close_attacks();
        let pos = ctx.character().position();
        if ctx.in_active_area() {
            with_state(ctx, |s| s.charge = Default::default());
            emit_fx_world(port_u02::FX_DISCHARGE, [pos[0], pos[1] + 150., pos[2]], ctx.yaw());
            trigger_roar_camera_shake(ctx);
        }
        port_u02::SOUND.play_monster_at(ctx, port_u02::SE_BOOM, pos);
        port_u02::SOUND.play_monster_at(ctx, port_u02::SE_FLINCH, pos);
        finish_rage_and_revert_stage(ctx, reason);
        ctx.request_action(ActionId::new(10, 7), TransitionMode::Interrupt);
        return;
    }

    if hp50_replenish && ctx.locally_owned() {
        arbiter_flies::summon_count_up_to(ctx, 3, arbiter_flies::MAX_ARBITER_FLIES);
    }
    if sync_zones {
        apply_hitzone_bank(ctx, ex_mode, angry);
    }
    if keep_native_enrage && ctx.locally_owned() && ctx.is_enraged() && ctx.enrage_frames() < 120.0 {
        ctx.extend_enrage(120.0);
    }
    let formation = with_state(ctx, |s| match (action.group, action.slot) {
        (3, 128) if s.opening_roar_started => 24,
        (3, 129) if s.dispatch == DispatchMode::MorphAngry => s.active_seq_clip,
        (3, 129) if s.dispatch == DispatchMode::RoarRefresh => 24,
        (3, 141) => 11,
        _ => 0,
    })
    .unwrap_or(0);
    arbiter_flies::sync_boss_state(ctx, formation, true, ex_mode);

    let current_energy = with_state(ctx, |s| s.energy as u8).unwrap_or_default();
    arbiter_flies::tick_link(ctx, dt, current_energy, stage, angry);
    arbiter_flies::tick_flock(ctx, action, dt);
    if action == ActionId::new(3, 163)
        && ctx.locally_owned()
        && ctx.entering_action()
        && !arbiter_flies::cross_active()
    {
        with_state(ctx, |s| s.tactics.ex.chain = 0);
    }
    let (energy, full) = with_state(ctx, |s| {
        if s.energy < 100. {
            s.full_announced = false;
        }
        let cue = s.energy >= 100.
            && !s.full_announced
            && action.group == 3
            && !matches!(action.slot, 128 | 129 | 141 | 142 | 157 | 158);
        s.full_announced |= cue;
        (s.energy, cue)
    })
    .unwrap_or_default();
    if full && ctx.in_active_area() {
        raised_howl(ctx);
        emit_fx_joint(ctx, port_u02::FX_SIPHON_GAIN, port_u02::JOINT_WING);
    }

    // Tick world Dragon orbs & siphon orbs
    let mut orbs = with_state(ctx, |s| core::mem::take(&mut s.orbs)).unwrap_or_default();
    orbs.tick(ctx);
    with_state(ctx, |s| s.orbs = orbs);

    // P43's native two-stage tail. Mirror the first cut to the shell and replicas.
    let tail_stage = ctx.part_break_stage(port_u02::TAIL_PART).unwrap_or(0);
    if tail_stage > 0 {
        with_state(ctx, |s| s.breaks.tail_cracked = true);
    }
    if tail_stage >= 2
        && !ctx.tail_detached()
        && ctx.locally_owned()
        && let Some(m) = ctx.character().joint_transform(u16::from(port_u02::TAIL_JOINT))
    {
        let yaw = Bearing::between_xz((0.0, 0.0), (-m[10], m[8])).yaw.offset(0x4000);
        let (s, c) = yaw.sin_cos();
        let landing = [m[12] + 260.0 * s, m[13], m[14] + 260.0 * c];
        if ctx.detach_tail(port_u02::TAIL_JOINT, landing) {
            port_u02::SOUND.play_monster_at(ctx, port_u02::SE_FLINCH, [m[12], m[13], m[14]]);
        }
    }
    if tail_stage > 0 && ctx.locally_owned() {
        let in_true_cc = is_true_control_cc(action);
        let trig = with_state(ctx, |s| {
            let t = s.stagger.on_tail_stage(tail_stage, in_true_cc);
            if t.is_some() {
                s.active_stagger_kind = None;
                s.prev_curve_yaw = 0;
            }
            t
        })
        .flatten();
        if trig.is_some() {
            ctx.close_attacks();
            ctx.request_action(ActionId::new(10, 7), TransitionMode::Interrupt);
            return;
        }
    }

    let pending_stagger = with_state(ctx, |s| s.stagger.pending_trigger.is_some()).unwrap_or(false);
    if pending_stagger && ctx.locally_owned() && !is_high_cc(action) {
        ctx.request_action(ActionId::new(10, 7), TransitionMode::Interrupt);
        return;
    }

    // Item 8: Persistent MHOL native orange eerie glow (`hod.dot_em013`) on BOTH head antennae + Angry aura VFX
    let sleeping = action == ActionId::new(10, 30);
    apply_stage_visibility(ctx, stage, false, sleeping);
    if !sleeping && ctx.in_active_area() {
        let (fire_horns, fire_aura) = with_state(ctx, |s| {
            s.horn_glow_timer += dt;
            let h = if s.horn_glow_timer >= 24.0 {
                s.horn_glow_timer = 0.0;
                true
            } else {
                false
            };
            let a = if angry {
                s.aura_timer += dt;
                if s.aura_timer >= 36.0 {
                    s.aura_timer = 0.0;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            (h, a)
        })
        .unwrap_or((false, false));
        if fire_horns && energy >= 25. {
            if lit_socket(broken, port_u02::JOINT_WING) {
                emit_fx_joint(ctx, port_u02::FX_DOT, port_u02::JOINT_WING);
            }
            if energy >= 50. {
                for j in [32, 20, 59, 71] {
                    if !lit_socket(broken, j) { continue; }
                    emit_fx_joint(ctx, port_u02::FX_DOT, j);
                }
            }
            if energy >= 75. {
                for j in [16, 79] {
                    emit_fx_joint(ctx, port_u02::FX_DOT, j);
                }
            }
        }
        if fire_horns && lit_socket(broken, port_u02::JOINT_HORN_L_TIP) {
            emit_fx_joint(ctx, port_u02::FX_DOT, port_u02::JOINT_HORN_L_TIP);
            emit_fx_joint(ctx, port_u02::FX_DOT, port_u02::JOINT_HORN_R_TIP);
        }
        if fire_aura {
            if let Some(parent) = ctx.character().particle_parent() {
                // action_transmode.xml. NK00 has two separate flame sockets.
                for (joint, offset) in [
                    (16, Some([0., 210., 105.])),
                    (16, Some([0., 140., 210.])),
                    (45, None),
                    (79, Some([0., 70., 0.])),
                    (10, None),
                ] {
                    if !lit_socket(broken, joint) { continue; }
                    unsafe {
                        port_u02::EFFECTS.emit(
                            port_u02::FX_RAGE,
                            Anchor::Joint {
                                parent,
                                joint,
                                offset,
                            },
                        );
                    }
                }
                for joint in [32, 20, 59, 71] {
                    if !lit_socket(broken, joint) { continue; }
                    emit_fx_joint(ctx, port_u02::FX_FEET, joint);
                }
                if !ctx.tail_detached() {
                    emit_fx_joint(ctx, port_u02::FX_TRAIL, port_u02::JOINT_TAIL);
                }
            }
        }
    }

    if ride_action(action) {
        tick_ride(ctx, action, dt, stage);
        return;
    }
    if tick_reactions(ctx, action) {
        return;
    }

    let spd = motion_speed_mult(angry, alive_flies);
    if action.group == 3 {
        tick_combat_action(ctx, action.slot, angry, spd);
        if ctx.locally_owned() && ctx.current_action() == action && ctx.network_controller().is_some() {
            send_body(ctx, action.slot, dt);
        }
    } else {
        run_single_clip_with_finish(ctx, CLIP_IDLE, &[], 1.0, false, |_, _| {}, |_| {});
    }
}

include!("arbiter_replica.rs");

pub(super) fn rage_clocks(ctx: &MonsterContext<'_>) -> u32 {
    with_state(ctx, |s| s.tactics.rage_clocks(s.angry_timer)).unwrap_or(0)
}

#[inline(never)]
pub(super) fn remote_state(ctx: &MonsterContext<'_>, energy: u8, stage: u8, word: u32) {
    let angry = word & 0x4000 != 0;
    if ctx.locally_owned() {
        return;
    }
    with_state(ctx, |s| {
        s.energy = energy as f32;
        s.stage = stage;
        if angry && word >> 17 != 0 {
            s.angry_timer = s.tactics.receive_clocks(word);
            s.pending_rage_exit = s.angry_timer <= 0.;
        } else if angry && !s.angry {
            s.angry_timer = ANGRY_DURATION_FRAMES;
            s.pending_rage_exit = false;
            s.tactics.guard_nova(s.ex_mode);
        } else if !angry {
            s.pending_rage_exit = false;
            s.angry_timer = 0.;
        }
        s.angry = angry;
    });
}

pub fn register() {
    if let Err(err) = mhfz_sdk::monster::register_port(&DEFINITION) {
        forge::log::prelude::error!("arbiter estrellian species register failed: {err:?}");
        return;
    }
    register_break_rewards();
    arbiter_gauge::install_hooks();
    arbiter_flies::register();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirement3_butterfly_stack_multiplier_exact_1_02_per_stack() {
        assert!((butterfly_stack_mult(0) - 1.0).abs() < 1e-6);
        assert!((butterfly_stack_mult(1) - 1.02).abs() < 1e-6);
        assert!((butterfly_stack_mult(5) - 1.02_f32.powi(5)).abs() < 1e-5);
        assert!((butterfly_stack_mult(8) - 1.02_f32.powi(5)).abs() < 1e-5); // clamped to cap 5
    }
}
