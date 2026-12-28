//! Estrellian (星龙 / em113_00) standalone custom species & combat plugin for MHGU Recomp.
#![no_std]
extern crate alloc;

mod arbiter;
mod arbiter_flies;
mod arbiter_flight;
mod flight_paths;
mod arbiter_gauge;
mod arbiter_orbs;
mod arbiter_tactics;
mod battle_music;
mod blades;
mod butterflies;
mod gear;
mod helm;
mod arbiter_set;
mod arbiter_entry;
mod progress;
mod hatchlings;
mod map_icon;
mod port;
mod port_u02;
mod ol_fx;
mod slain;
mod stagger;
mod tactics;
mod g3_link;
mod g3_combat;
mod g3_visuals;
include!("g3_mount.rs");

use butterflies::{OwnedEffect, Swarm};
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    geometry::{Angle, Bearing},
    monster::{
        ActionDecision, ActionId, BehaviorEvent, MonsterDefinition, MonsterEntity, Replication,
        TransitionMode, ailments, behavior,
        context::{MonsterContext, MotionSegment},
        species,
    },
    sync::Shared,
};
use stagger::{StaggerKind, StaggerTracker};

// ---- LMT Clip Indices (0..=46) ----
const CLIP_IDLE: u16 = 0;
const CLIP_WALK: u16 = 1;
const CLIP_RUN: u16 = 2;
const CLIP_DASH_START: u16 = 3;
const CLIP_DASH_LOOP: u16 = 4;
const CLIP_TURN_L90: u16 = 5;
const CLIP_TURN_R90: u16 = 6;
const CLIP_TURN_L180: u16 = 7;
const CLIP_TURN_R180: u16 = 8;
const CLIP_ROAR: u16 = 9;
const CLIP_ASSEMBLE: u16 = 11;
const CLIP_FORMAL_BITE: u16 = 12;
const CLIP_RIGHT_CLAW: u16 = 13;
const CLIP_LEFT_CLAW: u16 = 14;
const CLIP_BACK_TAIL_1: u16 = 15;
const CLIP_BACK_TAIL_2: u16 = 16;
const CLIP_SIDE_FLING_L: u16 = 17;
const CLIP_SIDE_FLING_R: u16 = 18;
const CLIP_CIRCULAR_SLASH: u16 = 19;
const CLIP_RUSH_DRIFT: u16 = 20;
const CLIP_RUSH_THUMP: u16 = 21;
const CLIP_JUMP_PRESSURE: u16 = 22;
const CLIP_JUMP_BACK: u16 = 23;
const CLIP_FORMATION_A: u16 = 24;
const ROAR_HIT: u32 = 72;
const SIEGE_SEND: u32 = ROAR_HIT + 26;
#[allow(dead_code)]
const CLIP_BUTTERFLY_GUARD: u16 = 25;
const CLIP_FLINCH: u16 = 26;           // em013_73 full (大硬直 / 眩晕 entry)
const CLIP_FALL_DOWN: u16 = 27;        // e031_64_anim (空中击坠 backflip)
const CLIP_GET_UP: u16 = 28;           // e031_65_anim (空中击坠 ground crash)
const CLIP_DIE: u16 = 29;
const CLIP_CIRCLE_L: u16 = 31;
const CLIP_CIRCLE_R: u16 = 32;
// New clips (33..=46)
const CLIP_STAGGER_SMALL: u16 = 33;     // em013_61 (小硬直)
const CLIP_STAGGER_MED_START: u16 = 34; // em013_73[0..52] (中硬直起手)
const CLIP_STAGGER_MED_END: u16 = 35;   // e031_62_anim (中硬直撑地回正)
const CLIP_DOWN_LOOP: u16 = 36;         // e031_66_anim[15..51] (倒地挣扎循环)
const CLIP_STAND_UP: u16 = 37;          // em013_67 (倒地起身)
const CLIP_TAIL_STUMBLE: u16 = 38;      // em013_74 (尾部小硬直 / 断尾向前摔倒)
const CLIP_TAIL_RECOVER: u16 = 39;      // em013_75 (断尾回正, -180°)
const CLIP_PARA_LOOP: u16 = 41;         // em013_69 (麻痹循环)
const CLIP_PARA_END: u16 = 42;          // em013_70 (麻痹恢复)
const CLIP_SLEEP_START: u16 = 43;       // e031_71_anim[0..122] (睡眠倒下)
const CLIP_SLEEP_LOOP: u16 = 44;        // e031_71_anim[122..201] (睡眠循环)
const CLIP_SIDE_HOP_L: u16 = 45;        // em013_jumpturn_l90 (左侧跳修正)
const CLIP_SIDE_HOP_R: u16 = 46;        // em013_jumpturn_r90 (右侧跳修正)
const CLIP_BACK_BITE: u16 = 47;         // em013_backattack (转头二连咬)

// ---- HDE Attack Row Indices (0..=14) ----
const HDE_JUMP_SLAM: u16 = 7;
const HDE_STARLIGHT_NOVA: u16 = 9;
const HDE_ROAR_SMALL: u16 = 12; // 0.133s (8f), 50m (5000cm), reaction=43 Normal Roar
const HDE_ROAR_HIGH: u16 = 13;  // 0.133s (8f), 50m (5000cm), reaction=46 High Roar

const RAGE_DURATION_FRAMES:f32=7200.;
const RAGE_DAMAGE_THRESHOLD:i32=1500;
const RAGE_FLY_KILL_THRESHOLD:u32=3;

const EMC_COMBAT_STATE: u8 = 1;

// ---- Species, Ailments & Hooks Definitions ----
static SPECIES: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..species::SpeciesDefinition::custom(
        port::SPECIES,
        port::RESOURCES,
        species::SpeciesName::Localized([
            Some(c"星龍"),
            Some(c"Estrellian"),
            Some(c"Estrellian"),
            Some(c"Estrellian"),
            Some(c"Estrellian"),
            Some(c"Estrellian"),
            Some(c"에스트렐리안"),
            Some(c"星龍"),
            Some(c"星龙"),
        ]),
        species::SpeciesIcon::Texture {
            code: port::ICON_CODE as u32,
            path: c"GUI\\mhol\\species\\em113_00",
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

static CAL_SPECIES: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..species::SpeciesDefinition::custom(
        port::CAL_SPECIES,
        port::CAL_RESOURCES,
        species::SpeciesName::Localized([
            Some(c"禍星龍"),
            Some(c"Doom Estrellian"),
            Some(c"Doom Estrellian"),
            Some(c"Doom Estrellian"),
            Some(c"Doom Estrellian"),
            Some(c"Doom Estrellian"),
            Some(c"화성룡"),
            Some(c"禍星龍"),
            Some(c"祸星龙"),
        ]),
        species::SpeciesIcon::Texture {
            code: port::CAL_ICON_CODE as u32,
            path: c"GUI\\mhol\\species\\em113_04",
        },
    )
};

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[
        MonsterEntity {
            hooks: Some(&HOOKS),
            directions: Some(&port::ATTACK_DIRECTIONS),
            ailments: Some(&AILMENTS),
            on_damage_queued: Some(on_damage_queued),
            attack_rate_bonus: Some(on_attack_rate_bonus),
            replication: Some(Replication::Native(&g3_link::CODEC)),
            ..MonsterEntity::new(&SPECIES)
        },
        MonsterEntity {
            hooks: Some(&HOOKS),
            directions: Some(&port::ATTACK_DIRECTIONS),
            ailments: Some(&AILMENTS),
            on_damage_queued: Some(on_damage_queued),
            attack_rate_bonus: Some(on_attack_rate_bonus),
            replication: Some(Replication::Native(&g3_link::CODEC)),
            ..MonsterEntity::new(&CAL_SPECIES)
        },
    ],
    ..MonsterDefinition::DEFAULT
};

#[derive(Clone, Copy, PartialEq)]
enum DispatchMode {
    None,
    Morph(u8),
    EnterRage,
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

struct ActorState {
    actor: u32,
    spawn: MonsterSpawn,
    area: u8,
    stage: u8, // 0 = Stage 1, 1 = Stage 2 (butterfly armor), 2 = Stage 3 (unleashed)
    ride:Ride,
    howl:Option<([OwnedEffect;2],f32)>,
    roar_step:u8,
    status_back:bool,
    refill:u8,
    refill_cd:f32,
    synced_clip:Option<(u8,u16)>,
    opening_done: bool,
    doom_opening_hit: bool,
    doom_rage_hit: bool,
    opening_yaw: Angle,
    aura: Aura,
    dispatch: DispatchMode,
    prev_curve_yaw: i32,
    claw_gain: f32,
    side_hop_clip: u16,
    stagger: StaggerTracker,
    missing: u8,
    active_stagger_kind: Option<StaggerKind>,
    control: ControlState,
    in_air: bool,
    last_action: ActionId,
    death: slain::Death,
    tactics: tactics::Tactics,
    walking: bool,
    pursuit: g3_combat::Pursuit,
    replica: g3_combat::BodyLink,
    active_seq_clip:u16,
    contact: Option<(u16,bool)>,
    timeline: Option<(u16, u16)>,
    swarm: Swarm,
    blades: blades::Blades,
    engaged_area: Option<u8>,
    // Item 12: Stage 3 Rage state machine
    rage_active: bool,
    rage_timer: f32,
    rage_dmg_accum: i32,
    rage_fly_kills: u32,
    rage_pending_enter: bool,
    rage_pending_exit: bool,
    rage_exiting_now: bool,
    rage_zones_applied: bool,
    applied_zone_stage: u8,
}

// Authentic MHOL 60130 (星龙) & 60131 (祸星龙) 3-stage hitzones:
// Stage 0 = Normal, Stage 1 = Amourd (butterfly armor), Stage 2 = Angry (unleashed).
// [cut, impact, shot, fire, water, thunder, ice, dragon, stun, 0]
static STAR_HZ: [[[u8; 10]; 8]; 3] = [
    // Stage 0: Normal (60130)
    [
        [50, 45, 45, 5, 25, 5, 10, 10, 50, 0],  // 0: Head
        [40, 35, 45, 5, 10, 10, 10, 10, 0, 0],  // 1: Neck
        [50, 40, 40, 5, 25, 5, 10, 10, 0, 0],   // 2: Body
        [35, 30, 35, 5, 20, 10, 10, 10, 0, 0],  // 3: LeftHand
        [35, 30, 35, 5, 20, 10, 10, 10, 0, 0],  // 4: RightHand
        [35, 30, 35, 5, 20, 10, 10, 10, 0, 0],  // 5: LeftFoot
        [35, 30, 35, 5, 20, 10, 10, 10, 0, 0],  // 6: RightFoot
        [45, 30, 20, 5, 20, 15, 10, 10, 0, 0],  // 7: Tail
    ],
    // Stage 1: Amourd (60130)
    [
        [20, 25, 45, 5, 25, 5, 10, 10, 50, 0],  // 0: Head
        [35, 35, 45, 5, 10, 10, 10, 10, 0, 0],  // 1: Neck
        [40, 45, 40, 5, 25, 5, 10, 10, 0, 0],   // 2: Body
        [20, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 3: LeftHand
        [20, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 4: RightHand
        [26, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 5: LeftFoot
        [26, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 6: RightFoot
        [20, 25, 20, 5, 20, 15, 10, 10, 0, 0],  // 7: Tail
    ],
    // Stage 2: Angry (60130)
    [
        [50, 35, 45, 5, 25, 5, 10, 10, 50, 0],  // 0: Head
        [45, 40, 45, 5, 10, 10, 10, 10, 0, 0],  // 1: Neck
        [45, 45, 40, 5, 25, 5, 10, 10, 0, 0],   // 2: Body
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 3: LeftHand
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 4: RightHand
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 5: LeftFoot
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 6: RightFoot
        [35, 30, 20, 5, 20, 15, 10, 10, 0, 0],  // 7: Tail
    ],
];

static CAL_HZ: [[[u8; 10]; 8]; 3] = [
    // Stage 0: Normal (60131 祸星龙 — weak to Fire 25/15, high Cut 60/90)
    [
        [60, 45, 45, 25, 5, 10, 10, 10, 50, 0], // 0: Head
        [60, 35, 45, 25, 5, 10, 10, 10, 0, 0],  // 1: Neck
        [90, 40, 40, 15, 5, 10, 10, 10, 0, 0],  // 2: Body
        [60, 30, 35, 15, 5, 10, 10, 10, 0, 0],  // 3: LeftHand
        [60, 30, 35, 15, 5, 10, 10, 10, 0, 0],  // 4: RightHand
        [60, 30, 35, 15, 5, 10, 10, 10, 0, 0],  // 5: LeftFoot
        [60, 30, 35, 15, 5, 10, 10, 10, 0, 0],  // 6: RightFoot
        [60, 30, 20, 15, 5, 10, 10, 10, 0, 0],  // 7: Tail
    ],
    // Stage 1: Amourd (60131)
    [
        [25, 25, 45, 5, 25, 5, 10, 10, 50, 0],  // 0: Head
        [35, 35, 45, 5, 10, 10, 10, 10, 0, 0],  // 1: Neck
        [40, 45, 40, 5, 25, 5, 10, 10, 0, 0],   // 2: Body
        [20, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 3: LeftHand
        [20, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 4: RightHand
        [26, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 5: LeftFoot
        [26, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 6: RightFoot
        [25, 25, 20, 5, 20, 15, 10, 10, 0, 0],  // 7: Tail
    ],
    // Stage 2: Angry (60131)
    [
        [50, 35, 45, 5, 25, 5, 10, 10, 50, 0],  // 0: Head
        [45, 40, 45, 5, 10, 10, 10, 10, 0, 0],  // 1: Neck
        [45, 45, 40, 5, 25, 5, 10, 10, 0, 0],   // 2: Body
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 3: LeftHand
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 4: RightHand
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 5: LeftFoot
        [40, 35, 35, 5, 20, 10, 10, 10, 0, 0],  // 6: RightFoot
        [35, 30, 20, 5, 20, 15, 10, 10, 0, 0],  // 7: Tail
    ],
];

fn apply_estrellian_stage_zones(ctx: &MonsterContext<'_>, stage: u8) {
    let idx = usize::from(stage.min(2));
    let bank = if ctx.kind() == port::CAL_SPECIES {
        &CAL_HZ[idx]
    } else {
        &STAR_HZ[idx]
    };
    let actor = ctx.actor_address();
    unsafe {
        let status = *((actor + 0x1428) as *const u32);
        if status == 0 {
            return;
        }
        for i in 0..8usize {
            *((status + 0x418 + (i as u32) * 4) as *mut u32) = bank[i].as_ptr() as u32;
        }
    }
}

static ACTORS: Shared<[Option<ActorState>; 10]> = Shared::new([const { None }; 10]);

fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut ActorState) -> R) -> Option<R> {
    let slot_idx = ctx.roster_slot()?;
    ACTORS.with(|actors| {
        let slot = &mut actors[slot_idx];
        let reset = slot
            .as_ref()
            .is_none_or(|s| s.actor != ctx.actor_address() || s.spawn != ctx.spawn());
        if reset {
            *slot = Some(ActorState {
                actor: ctx.actor_address(),
                spawn: ctx.spawn(),
                area: ctx.character().area(),
                stage: 0,
                ride:Ride::default(), howl:None,roar_step:0,status_back:false,refill:0,refill_cd:0.,synced_clip:None,
                opening_done: false,
                doom_opening_hit: false,
                doom_rage_hit: false,
                opening_yaw: Angle::from_units(ctx.yaw()),
                aura: Aura::default(),
                dispatch: DispatchMode::None,
                prev_curve_yaw: 0,
                claw_gain: 1.,
                side_hop_clip: CLIP_SIDE_HOP_L,
                stagger: StaggerTracker::new(port::PART_BASE_THRESHOLDS),
                missing: 0,
                active_stagger_kind: None,
                control: ControlState::default(),
                in_air: false,
                last_action: ActionId::new(0, 0),
                death: slain::Death::default(),
                tactics: tactics::Tactics::default(),
                walking: false,
                pursuit:Default::default(), replica:Default::default(),
                active_seq_clip:0, contact:None,
                timeline: None,
                swarm: Swarm::default(),
                blades: blades::Blades::default(),
                engaged_area: None,
                rage_active: false,
                rage_timer: 0.0,
                rage_dmg_accum: 0,
                rage_fly_kills: 0,
                rage_pending_enter: false,
                rage_pending_exit: false,
                rage_exiting_now: false,
                rage_zones_applied: false,
                applied_zone_stage: u8::MAX,
            });
        }
        slot.as_mut().map(f)
    })
}

fn is_high_cc_action(action: ActionId) -> bool {
    // Group 10 covers all higher-priority CC (paralysis 31, stun 32, sleep 29/30/69,
    // traps 96..=102, mounts, downs, active staggers) and Group 11 is slain.
    action.group == 10 || action.group == 11
}

/// True ONLY for genuine high-priority CC (para/stun/sleep/trap/mount/death) — NOT for
/// GU's simultaneous native group-10 part-break reaction, so TailBreak1/TailSever are NEVER suppressed!
fn is_true_control_cc(action: ActionId) -> bool {
    matches!(action.group, 11 | 13)
        || (action.group == 10 && (is_control_slot(action.slot) || matches!(action.slot,154..=174)))
}

fn is_control_slot(slot: u8) -> bool {
    matches!(slot, 29..=32 | 69 | 96..=102)
}

fn compute_is_airborne(action: ActionId, sample: f32) -> bool {
    if action.group != 3 || !sample.is_finite() {
        return false;
    }
    match action.slot {
        // JumpPressure (139): true high-altitude airborne window (b0.y >= 550cm, peak 899cm).
        // Low ground hops (JumpBack 140 / SideHop 148, b0.y <= 529cm / 395cm) must NOT trigger
        // the sky-high AirDunk clip (starts at b0.y = 593->816cm) or they visually teleport upward.
        139 => (104.0..=198.0).contains(&sample),
        _ => false,
    }
}

// MOD groups are split at original OL skin boundaries. The low five bits
// represent head, back, left claw, right claw and tail spines respectively.
#[inline(never)]
fn draw_shell(ctx: &mut MonsterContext<'_>, stage: u8, missing: u8, arbiter: bool) {
    let intact = |i: u8| missing & (1u8 << i) == 0;
    let base = if arbiter { 20 } else { 19 };
    let final_form = stage >= 2;
    let attached = !ctx.tail_detached();
    for i in 0..5u8 {
        let visible = intact(i) && (i != 4 || attached);
        // G3 reuses the same horn and tail skin in every form.
        let shared = !arbiter && (i == 0 || i == 4);
        ctx.set_draw_group_visible(base + u16::from(i), visible && (!final_form || shared));
        if !shared {
            let alt = if arbiter { 25 } else { 23 };
            ctx.set_draw_group_visible(alt + u16::from(i), visible && final_form);
        }
    }
}

#[inline(never)]
fn apply_stage_visibility(ctx: &mut MonsterContext<'_>, stage: u8, dead: bool, sleeping: bool) {
    let tail_intact = !ctx.tail_detached();
    let owner = ctx.locally_owned();
    let tail = ctx.part_break_stage(port::TAIL_PART).unwrap_or(0);
    let missing = with_state(ctx, |s| {
        if owner {
            for (i, part) in [0, 2, 3, 4].into_iter().enumerate() {
                if s.stagger.completions[part] >= 2 { s.missing |= 1 << i; }
            }
        }
        if tail != 0 || !tail_intact { s.missing |= 16; }
        s.missing
    }).unwrap_or(0);
    draw_shell(ctx, stage, missing, false);
    ctx.set_draw_group_visible(port::GROUP_BODY_MAIN, true);
    ctx.set_draw_group_visible(port::GROUP_TAIL_INTACT, tail_intact);
    let (away, engaged) = with_state(ctx, |s| (s.swarm.away(), s.engaged_area.is_some()))
        .unwrap_or((0, false));
    // During active combat, hide Estrellian-locked skinned companion butterflies so ALL active
    // butterflies are independent, freely roaming, killable world-space units (Items 1 & 5)!
    for i in 0..10 {
        ctx.set_draw_group_visible(
            port::GROUP_FLYING_BUTTERFLIES + i,
            !dead
                && !sleeping
                && !engaged && ctx.locally_owned()
                && usize::from(i) < butterflies::count(stage)
                && away & (1 << i) == 0,
        );
    }
    let eyes_closed = dead || sleeping;
    ctx.set_draw_group_visible(port::GROUP_OPEN_EYES, !eyes_closed);
    ctx.set_draw_group_visible(port::GROUP_CLOSED_EYES, eyes_closed);
    match stage {
        0 => {
            ctx.set_draw_group_visible(port::GROUP_STAGE1_ARMOR, true);
            ctx.set_draw_group_visible(port::GROUP_STAGE2_BUTTERFLY, false);
            ctx.set_draw_group_visible(port::GROUP_STAGE3_UNLEASHED, false);
            ctx.set_draw_group_visible(port::GROUP_STAGE2_TAIL_INTACT, false);
            ctx.set_draw_group_visible(port::GROUP_STAGE3_TAIL_INTACT, false);
        }
        1 => {
            ctx.set_draw_group_visible(port::GROUP_STAGE1_ARMOR, true);
            ctx.set_draw_group_visible(port::GROUP_STAGE2_BUTTERFLY, true);
            ctx.set_draw_group_visible(port::GROUP_STAGE3_UNLEASHED, false);
            ctx.set_draw_group_visible(port::GROUP_STAGE2_TAIL_INTACT, tail_intact);
            ctx.set_draw_group_visible(port::GROUP_STAGE3_TAIL_INTACT, false);
        }
        _ => {
            ctx.set_draw_group_visible(port::GROUP_STAGE1_ARMOR, false);
            ctx.set_draw_group_visible(port::GROUP_STAGE2_BUTTERFLY, false);
            ctx.set_draw_group_visible(port::GROUP_STAGE3_UNLEASHED, true);
            ctx.set_draw_group_visible(port::GROUP_STAGE2_TAIL_INTACT, false);
            ctx.set_draw_group_visible(port::GROUP_STAGE3_TAIL_INTACT, tail_intact);
        }
    }
}

#[derive(Default)]
struct Aura {
    missing:u8,
    age: f32,
    stage: u8,
    surfaces: [OwnedEffect; 2],
    flames: [OwnedEffect; 2],
    sparks: [OwnedEffect; 8],
}

fn wing_aura(ctx: &MonsterContext<'_>, stage: u8) {
    let Some(mut aura) = with_state(ctx, |s| core::mem::take(&mut s.aura)) else {
        return;
    };
    if stage == 0 || !ctx.in_active_area() {
        return;
    }
    let missing=with_state(ctx,|s|s.missing).unwrap_or(0);
    if aura.stage != stage || aura.missing!=missing {
        aura = Aura {
            missing, stage,
            age: 719.,
            ..Aura::default()
        };
    }
    update_aura(ctx, &mut aura, stage);
    with_state(ctx, |s| s.aura = aura);
}

fn update_aura(ctx: &MonsterContext<'_>, aura: &mut Aura, stage: u8) {
    use mhgu_sdk::particle::Anchor;
    let delta = scene_frames();
    if delta <= 0. {
        return;
    }
    let t = aura.age;
    let end = t + delta.min(6.);
    aura.age = end % 720.;
    let due = |n: f32| (t / n) as u32 != (end / n) as u32;
    if !due(12.) && !due(30.) && !due(144.) {
        return;
    }
    let Some(parent) = ctx.character().particle_parent() else {
        return;
    };
    let emit = |route, joint, offset| {
        let flag=match joint {45=>1,12=>2,18=>4,30=>8,82=>16,_=>0};
        if aura.missing & flag !=0 {return OwnedEffect::default();}
        OwnedEffect::emit(
            route,
            Anchor::JointPose {
                parent,
                joint,
                offset: Some(offset),
            },
        )
    };
    if due(30.) {
        aura.surfaces[(end / 30.) as usize % 2] = emit(
            if stage == 1 {
                port::FX_CLOAK
            } else {
                port::FX_PLUME
            },
            port::JOINT_WING,
            [0.; 3],
        );
    }
    if due(144.) {
        for (i, side) in [-1., 1.].into_iter().enumerate() {
            aura.flames[i] = emit(
                port::FX_FLAME,
                port::JOINT_WING,
                if stage == 1 {
                    [side * 125., 85., 120.]
                } else {
                    [side * 184., 216., 70.]
                },
            );
        }
    }
    if due(12.) {
        let step = (end / 12.) as usize;
        if step % 2 == 0 {
            let sign = if step % 4 == 0 { 1. } else { -1. };
            if step % 6 == 0 {
                aura.sparks[step % 8] = emit(
                    port::FX_DOT,
                    port::JOINT_HD00 as i16,
                    [sign * 102., 2., -186.],
                );
            } else {
                aura.sparks[step % 8] = emit(
                    port::FX_DOT,
                    port::JOINT_WING,
                    if stage == 1 {
                        [sign * 122., 80., 120.]
                    } else {
                        [sign * 190., 260., 80.]
                    },
                );
            }
        } else {
            let (joint, offset) = [
                (port::JOINT_AL, [87., 50., -200.]),
                (port::JOINT_AR, [87., -50., -200.]),
                (port::JOINT_TAIL, [0.; 3]),
                (port::JOINT_FL, [94., 34., -150.]),
                (port::JOINT_FR, [94., -34., -150.]),
                (port::JOINT_NECK, [0., 308., 133.]),
            ][(step / 2) % 6];
            if (stage == 2 || joint == port::JOINT_TAIL)
                && (joint != port::JOINT_TAIL || !ctx.tail_detached())
            {
                aura.sparks[step % 8] = emit(
                    if joint == port::JOINT_NECK {
                        port::FX_DOT_L
                    } else {
                        port::FX_DOT
                    },
                    joint,
                    offset,
                );
            }
        }
    }
}

fn stage_speed(stage: u8, enraged: bool) -> f32 {
    let base = match stage {
        0 => 0.88,
        1 => 0.96,
        _ => 1.06,
    };
    if enraged { base * 1.1 } else { base }
}

fn is_actor_enraged(ctx: &MonsterContext<'_>) -> bool {
    let Some(slot_idx) = ctx.roster_slot() else {
        return false;
    };
    ACTORS.with(|actors| {
        actors[slot_idx]
            .as_ref()
            .is_some_and(|s| s.actor == ctx.actor_address() && s.rage_active)
    })
}

/// Item 12: Enraged Estrellian deals 1.1x damage via GU's `0xc0528` attack-rate bonus hook.
extern "C" fn on_attack_rate_bonus(ctx: &MonsterContext<'_>) -> f32 {
    if is_actor_enraged(ctx) {
        ctx.attack_rate() * 0.1
    } else {
        0.0
    }
}

/// Item 10:
/// Ensures Estrellian `CircularSlash (3:136)` and Arbiter `CircularSlash (3:136)` / `RoundAttack (3:152)`
/// are ALWAYS guardable whenever the hunter's front 180° faces the monster's body center.
/// (`hit + 12` = `CONTACT_OWNER` attacking monster; `hit + 176` is the defending hunter!)
#[forge::hook(offset = 0x16da88)]
unsafe fn circular_slash_guard_direction(manager: u32, hit: u32, start: u32, end: u32) -> u32 {
    if hit != 0 {
        let owner = unsafe { *((hit + 12) as *const u32) };
        if owner != 0
            && let Some(ctx) = unsafe { MonsterContext::from_raw(owner) }
        {
            let kind = ctx.kind();
            let act = ctx.current_action();
            let hit_pos = if end != 0 {
                let p = unsafe { (end as *const [f32; 3]).read_unaligned() };
                p.iter().all(|v| v.is_finite()).then_some(p)
            } else {
                None
            };
            // Only the primary tail contact uses body-facing guard direction.
            // An orb or an independent blast can still be live during this action.
            let primary_tail = kind == port_u02::SPECIES
                && act.group == 3 && matches!(act.slot, 133 | 153)
                && hit == unsafe { *((owner + 5160) as *const u32) } + 2456;
            let fix_guard = primary_tail || (port::boss(kind) && act == ActionId::new(3, 136))
                || (kind == port_u02::SPECIES
                    && (act == ActionId::new(3, 136) || act == ActionId::new(3, 152)));
            if fix_guard {
                let m_pos = ctx.character().position();
                let h_pos = hit_pos
                    .filter(|p| libm::hypotf(p[0] - m_pos[0], p[2] - m_pos[2]) < 3500.0)
                    .or_else(|| {
                        let hunters = ctx.hunters_in_area();
                        hunters
                            .iter()
                            .flatten()
                            .copied()
                            .min_by(|a, b| {
                                let da = libm::hypotf(a[0] - m_pos[0], a[2] - m_pos[2]);
                                let db = libm::hypotf(b[0] - m_pos[0], b[2] - m_pos[2]);
                                da.total_cmp(&db)
                            })
                    });
                if let Some(hp) = h_pos {
                    let travel = Bearing::between_xz((m_pos[0], m_pos[2]), (hp[0], hp[2])).yaw;
                    return u32::from(travel.units());
                }
            }
        }
    }
    original!(manager, hit, start, end)
}

fn update_tail_and_breaks(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let tail_stage = ctx.part_break_stage(port::TAIL_PART).unwrap_or(0);
    // Only suppress tail break / sever stagger during TRUE high-priority CC (para/stun/sleep/trap/mount/death),
    // NEVER during GU's simultaneous native group-10 part-break reaction!
    let in_true_cc = is_true_control_cc(action);

    // Stage 2 (断尾): detach severed tail with 260cm launch trajectory matching em113_00_option LMT!
    if tail_stage >= 2
        && !ctx.tail_detached()
        && ctx.locally_owned()
        && let Some(m) = ctx.character().joint_transform(u16::from(port::TAIL_JOINT))
    {
        let yaw = Bearing::between_xz((0.0, 0.0), (-m[10], m[8]))
            .yaw
            .offset(0x4000);
        let (sin, cos) = yaw.sin_cos();
        let landing = [m[12] + 260.0 * sin, m[13], m[14] + 260.0 * cos];
        if ctx.detach_tail(port::TAIL_JOINT, landing) {
            port::SOUND.play_monster_at(ctx, port::SE_FLINCH, [m[12], m[13], m[14]]);
        }
    }

    // Track 2-stage tail breaks: Stage 1 -> TailBreak1 (尾部小硬直), Stage 2 -> TailSever (断尾硬直)
    let mut forced_tail_reaction = false;
    if tail_stage > 0 && ctx.locally_owned() {
        let triggered = with_state(ctx, |s| {
            let trig = s.stagger.on_tail_stage(tail_stage, in_true_cc);
            if let Some(act) = trig {
                // If GU already entered a native group-10 break reaction on the exact same hit,
                // clear active_stagger_kind so tick_reactions immediately picks up TailBreak1/TailSever!
                s.active_stagger_kind = None;
                s.prev_curve_yaw = 0;
                Some(act)
            } else {
                None
            }
        })
        .flatten();
        if triggered.is_some() {
            forced_tail_reaction = true;
            // Always interrupt into 10:7 (or restart 10:7 cleanly if GU jumped into another group-10 slot)
            ctx.request_action(ActionId::new(10, 7), TransitionMode::Interrupt);
        }
    }

    if ctx.locally_owned() {
        let counts = with_state(ctx, |s| s.stagger.completions).unwrap_or([0; 8]);
        let mut mask = 0u16;
        if counts[0] >= 2 {
            mask |= 1 << 1; // Head break reward bit
        }
        if counts[2] >= 2 || counts[3] >= 2 || counts[4] >= 2 {
            mask |= 1 << 2; // Body/Claw break reward bit
        }
        if tail_stage >= 1 {
            mask |= 1 << 3; // Tail Stage 1 break reward bit
        }
        if mask != 0 {
            ctx.mark_broken_parts(mask);
        }
    }
    forced_tail_reaction
}

fn maintain_recognition(ctx: &MonsterContext<'_>, slot: u8) {
    let actor = ctx.actor_address();
    unsafe {
        let status = ((actor + 5160) as *const u32).read();
        let remaining = ((status + 712 + u32::from(slot) * 4) as *const f32).read();
        if remaining > 60. || ((actor + 30184) as *const u32).read() == 0 {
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
    let Some(slot) = hunters.iter().position(Option::is_some) else {
        with_state(ctx, |s| s.engaged_area = None);
        return;
    };
    for (i, hunter) in hunters.iter().enumerate() {
        if detected & (1 << i) != 0 && hunter.is_some() {
            maintain_recognition(ctx, i as u8);
        }
    }
    if ctx.primary_target_position().is_none() {
        ctx.track_hunter(slot as u8);
    }
    let battle_phase = unsafe {
        let status = *((ctx.actor_address() + 0x1428) as *const u32);
        if status != 0 { *((status + 0x2c0) as *const u32) } else { 0 }
    };
    let need_engage = detected == 0
        || battle_phase != 1
        || with_state(ctx, |s| s.engaged_area != Some(area)) == Some(true);
    if need_engage {
        ctx.track_hunter(slot as u8);
        ctx.engage_hunter(slot as u8);
    }
    if detected != 0 || ctx.detected_hunters() != 0 {
        with_state(ctx, |s| s.engaged_area = Some(area));
    }
}

fn update_blades(ctx: &mut MonsterContext<'_>, _stage: u8, clear: bool) {
    let Some((mut blades, moved)) = with_state(ctx, |s| {
        (
            core::mem::take(&mut s.blades),
            s.area != ctx.character().area(),
        )
    }) else {
        return;
    };
    blades.update(ctx, clear || moved);
    with_state(ctx, |s| {
        s.blades = blades;
    });
}

fn begin_blade_volley(ctx: &MonsterContext<'_>, stage: u8, slot: u8) {
    if stage != 1 {
        return;
    }
    with_state(ctx, |s| {
        s.blades
            .begin_volley(slot, u32::from(ctx.yaw()) ^ (ctx.health().0 as u32));
    });
}

fn launch_blades(ctx: &mut MonsterContext<'_>, stage: u8, slot: u8, frame: u32) {
    if stage != 1 {
        return;
    }
    let Some(mut blades) = with_state(ctx, |s| core::mem::take(&mut s.blades)) else {
        return;
    };
    blades.launch(ctx, slot, frame);
    with_state(ctx, |s| s.blades = blades);
}

fn order_dives(_ctx: &MonsterContext<'_>, _stage: u8, _count: usize) {
    hatchlings::command(_ctx,_count,false,false);
}

fn update_swarm(ctx: &mut MonsterContext<'_>, _action: ActionId, _stage: u8, _sleeping: bool) {
    let Some(slot_idx) = ctx.roster_slot() else {
        return;
    };
    let area = ctx.character().area();
    let extracted = ACTORS.with(|actors| {
        let s = actors[slot_idx].as_mut()?;
        if s.actor != ctx.actor_address() {
            return None;
        }
        if s.area != area {
            s.area = area;
        }
        Some(core::mem::take(&mut s.swarm))
    });
    let Some(mut swarm) = extracted else {
        return;
    };
    // Keep legacy skeleton-tethered Swarm cleared; combat Starlight Butterflies now run as
    // real independent custom GU monster species `em113_01` (星羽蝶) in Boss Slot 1!
    swarm.clear(ctx);
    
    ACTORS.with(|actors| {
        if let Some(s) = actors[slot_idx]
            .as_mut()
            .filter(|s| s.actor == ctx.actor_address())
        {
            s.swarm = swarm;
        }
    });
}

// ---- Higher-priority CC (Sleep / Paralysis / Stun / Traps) ----
fn synthetic_hold(ctx: &MonsterContext<'_>) -> bool {
    let status = unsafe { *((ctx.actor_address() + 5160) as *const u32) };
    status != 0 && unsafe { *((status + 24072) as *const u8) } & 4 == 0
}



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
            CLIP_GET_UP,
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
    if c.clip==0 && matches!(kind,StaggerKind::Large|StaggerKind::AirDunk) && !timed {
        with_state(ctx,|s|{if s.status_back {s.status_back=false;s.stage=0;s.doom_rage_hit=false;s.refill=0;s.tactics.reset();}});
    }
    let path = reaction_path(kind);
    let entry = c.clip == 0;
    let sample = ctx.character().motion_sample();
    if !entry {
        if c.clip != 44 {
            timeline(ctx,c.clip,with_state(ctx,|s|s.stage).unwrap_or(0),false);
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
    // Clip 27 (e031_64) completes its backflip descent at f=56 (b0.y=334, matching Clip 28 f=0 b0.y=279),
    // and then freezes rigid in mid-air from f=56..112. Hand off cleanly to Clip 28 at f=56!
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
            30 => CLIP_SLEEP_LOOP,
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
            } else if matches!(clip, CLIP_GET_UP | CLIP_DOWN_LOOP) {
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

fn target(ctx: &MonsterContext<'_>) -> Option<(Angle, i16, f32)> {
    let (_, [x, _, z]) = live_target(ctx,&ctx.hunters_in_area())?;
    let [px, _, pz] = ctx.simulation_position();
    let bearing = Bearing::between_xz((px, pz), (x, z));
    let delta = Angle::from_units(ctx.yaw()).delta_to(bearing.yaw);
    Some((bearing.yaw, delta, bearing.distance))
}

unsafe extern "C" fn choose_action(
    ctx: &mut MonsterContext<'_>,
    requested: ActionId,
    mode: TransitionMode,
) -> ActionDecision {
    if !ctx.locally_owned() || ctx.health().0 <= 0 {
        return ActionDecision::Native;
    }
    if requested == ActionId::new(3, 128) && with_state(ctx, |s| s.opening_done) == Some(true) {
        return ActionDecision::Replace {
            action: ActionId::new(3, 129),
            mode,
        };
    }
    if requested != ActionId::new(3, 146) {
        return ActionDecision::Native;
    }
    // Item 12: When Stage 3 Rage timer (90s) expires, ALWAYS force ThreatRoar (150) to exit Rage!
    let slot = target(ctx).and_then(|(_,diff,distance)| {
        let alive=hatchlings::alive_count();
        let cal=ctx.kind()==port::CAL_SPECIES;
        let ready=!cal || (alive>=2 && hatchlings::besiege_ready(ctx));
        with_state(ctx,|s|{
            if s.rage_pending_exit || s.rage_exiting_now {s.rage_exiting_now=true;return 154}
            if s.rage_pending_enter && !s.rage_active {return if s.stage==1{152}else{153}}
            let choice=s.tactics.choose(s.stage,diff,distance,!ctx.tail_detached(),alive,cal,ready);
            if s.stage==2 && (choice==141 || alive==0 || (cal && alive<4)) {
                s.refill=if choice==141 || cal {4}else{5};
            }
            choice
        })
    }).unwrap_or(147);
    ActionDecision::Replace {
        action: ActionId::new(3, slot),
        mode,
    }
}

fn steer(ctx: &mut MonsterContext<'_>, target: Angle, units: f32) {
    let delta = scene_frames().min(3.);
    ctx.set_yaw(Angle::from_units(ctx.yaw()).step_toward(target, (units * delta) as u16));
}

// Shared opening, transformation and siege timing. No full-screen refraction
// or camera impulse. Track one hit per action even if the pose sample rewinds.
#[inline(never)]
fn roar(ctx:&mut MonsterContext<'_>,high:bool) {
    let doom=ctx.kind()==port::CAL_SPECIES;
    if !with_state(ctx,|s|{
        if s.roar_step!=0 {return false}
        s.roar_step=1;
        if doom {s.tactics.block_siege();}
        true
    }).unwrap_or(false) {return}
    let root=ctx.character().position();
    ctx.world_attack_at(if high {HDE_ROAR_HIGH} else {HDE_ROAR_SMALL},root,1.,0.,0.);
    port::SOUND.play_monster_at(ctx, if high {8} else {port::SE_ROAR_LIT},root);
    if !ctx.in_active_area(){return}
    use mhgu_sdk::particle::Anchor;
    let head=ctx.character().joint_position(port::JOINT_HD00)
        .filter(|p|p.iter().all(|v|v.is_finite())).unwrap_or([root[0],root[1]+200.,root[2]]);
    let effects=[
        OwnedEffect::emit(port::FX_ROAR_GROUND,Anchor::World(root,ctx.yaw())),
        OwnedEffect::emit(port::FX_MOTES,Anchor::World(head,ctx.yaw())),
    ];
    with_state(ctx,|s|s.howl=Some((effects,30.)));
}

fn area_impact(ctx: &mut MonsterContext<'_>, row: u16, mut pos: [f32; 3], scale: f32) {
    use mhgu_sdk::particle::Anchor;
    ctx.world_attack_at(row, pos, scale, 0., 0.);
    if !ctx.in_active_area() || !pos.iter().all(|v| v.is_finite()) {
        return;
    }
    pos[1] = ctx.character().floor_at(pos).unwrap_or(ctx.character().position()[1]) + 6.;
    let radius = if row == HDE_STARLIGHT_NOVA {
        480.
    } else {
        360.
    };
    unsafe {
        port::effects().emit(
            port::FX_RING,
            Anchor::ScaledWorld {
                position: pos,
                angles: [0; 3],
                scale: scale * radius / 360.,
            },
        );
    }
}

fn branch(ctx:&MonsterContext<'_>,s:&ActorState,slot:u8)->u16{
    let Some((_,diff,distance))=target(ctx) else{return 0};
    match slot{
        129 if s.tactics.wants_turn(s.stage,diff,distance,!ctx.tail_detached())=>match (diff>=0,diff.unsigned_abs()>21000) {
            (true,true)=>CLIP_TURN_L180,(false,true)=>CLIP_TURN_R180,
            (true,false)=>CLIP_TURN_L90,(false,false)=>CLIP_TURN_R90
        },
        145=>if diff>=0{CLIP_CIRCLE_L}else{CLIP_CIRCLE_R},
        148=>if diff>=0{CLIP_SIDE_HOP_L}else{CLIP_SIDE_HOP_R},
        _=>0
    }
}
fn branch_clip(ctx:&MonsterContext<'_>,slot:u8)->u16{
    let fallback=if slot==145{CLIP_CIRCLE_L}else{CLIP_SIDE_HOP_L};
    with_state(ctx,|s|{
        if ctx.entering_action(){
            let clip=s.synced_clip.take().filter(|v|v.0==slot).map(|v|v.1).unwrap_or_else(||branch(ctx,s,slot));
            s.side_hop_clip=if clip==0{fallback}else{clip};
        }
        s.side_hop_clip
    }).unwrap_or(fallback)
}
// An action can restart or be replayed after a handoff. Only the first
// marker in the spawn (opening) or current stage-three cycle (rage) may hit.
fn claim_roar(ctx: &MonsterContext<'_>, high: bool) -> bool {
    if ctx.kind() != port::CAL_SPECIES { return true; }
    with_state(ctx, |s| {
        let hit = if high { &mut s.doom_rage_hit } else { &mut s.doom_opening_hit };
        !core::mem::replace(hit, true)
    }).unwrap_or(false)
}

fn tick_dispatcher(ctx: &mut MonsterContext<'_>,slot:u8) {
    if ctx.entering_action() {
        let mode = with_state(ctx, |s| {
            if matches!(slot,151..=153){
                s.tactics.interrupt();
                s.dispatch=if slot==153{DispatchMode::EnterRage}else{DispatchMode::Morph(slot-150)};
                return s.dispatch
            }
            let clip=s.synced_clip.take().filter(|v|v.0==129).map(|v|v.1).unwrap_or_else(||branch(ctx,s,129));
            let choice=if (5..=8).contains(&clip){
                DispatchMode::Turn{clip,target_yaw:target(ctx).map(|v|v.0).unwrap_or(Angle::from_units(ctx.yaw()))}
            }else{DispatchMode::None};
            s.dispatch = choice;
            choice
        })
        .unwrap_or(DispatchMode::None);

        if mode == DispatchMode::None {
            ctx.resume_emc();
            return;
        }
    }

    let mode = with_state(ctx, |s| s.dispatch).unwrap_or(DispatchMode::None);
    match mode {
        DispatchMode::None => ctx.resume_emc(),
        DispatchMode::Morph(next_stage) => {
            timeline(ctx, CLIP_ASSEMBLE, next_stage, ctx.entering_action());
            let seg = [MotionSegment {
                clip: CLIP_ASSEMBLE,
                markers: &[80, 140, 200, 260, 330],
                transition: MotionSegment::ON_END,
            }];
            let mut completed = false;
            ctx.tick_motion_sequence_with(
                0,
                &seg,
                |_, _| 8.0,
                |ctx, _, frame, _| {
                    // Authentic MHOL 1->2 morph: top up butterflies one at a time if < 4 before assembly!
                    if next_stage == 1 && matches!(frame, 80 | 140 | 200 | 260) {
                        hatchlings::summon_one_up_to(ctx, 4);
                    } else if frame == 330 {
                        with_state(ctx, |s| {
                            s.tactics.reset();
                            if next_stage < 2 { s.doom_rage_hit = false; }
                            s.stage = next_stage;
                            s.rage_dmg_accum=0; s.rage_fly_kills=0; s.refill=0;
                            // Item 12: Immediately enter Rage upon reaching Stage 3!
                            if next_stage >= 2 {
                                s.rage_pending_enter = true;
                            }
                        });
                        apply_stage_visibility(ctx, next_stage, false, false);
                        let pos = ctx.world_offset([0.0, 120.0, 0.0]);
                        area_impact(ctx, HDE_STARLIGHT_NOVA, pos, 1.0);
                    }
                },
                |ctx| {
                    completed = true;
                    ctx.resume_emc();
                },
            );
            if completed {with_state(ctx,|s|s.dispatch=DispatchMode::None);}
            if !completed {
                ctx.set_motion_speed(1.25);
            }
        }
        DispatchMode::EnterRage => {
            timeline(ctx,CLIP_FORMATION_A,with_state(ctx,|s|s.stage).unwrap_or(0),ctx.entering_action());
            // Item 12: Stage 3 Rage entry = Rearing Roar (`CLIP_FORMATION_A`) + High Roar (0.133s, 50m)!
            let seg = [MotionSegment {
                clip: CLIP_FORMATION_A,
                markers: &[ROAR_HIT],
                transition: MotionSegment::ON_END,
            }];
            let mut completed = false;
            ctx.tick_motion_sequence_with(
                0,
                &seg,
                |_, _| 8.0,
                |ctx, _, frame, _| {
                    if frame == ROAR_HIT && claim_roar(ctx, true) {
                        roar(ctx,true);
                        let _ = ctx.start_enrage(RAGE_DURATION_FRAMES);
                        apply_estrellian_stage_zones(ctx, 2);
                        with_state(ctx, |s| {
                            s.applied_zone_stage = 2;
                            s.rage_active = true;
                            s.rage_timer = RAGE_DURATION_FRAMES;
                            s.rage_dmg_accum = 0;
                            s.rage_fly_kills = 0;
                            s.rage_pending_enter = false;
                            s.rage_pending_exit = false;
                            s.rage_exiting_now = false;
                            s.rage_zones_applied = true;
                        });
                    }
                },
                |ctx| {
                    completed = true;
                    with_state(ctx, |s| {
                        // Safety: if interrupted/finished cleanly after roar, ensure rage is marked active
                        if s.rage_pending_enter {
                            s.rage_pending_enter = false;
                            s.rage_active = true;
                            s.rage_timer = RAGE_DURATION_FRAMES;
                            s.rage_dmg_accum = 0;
                            s.rage_fly_kills = 0;
                        }
                        s.dispatch = DispatchMode::None;
                    });
                    ctx.resume_emc();
                },
            );
            if !completed {
                ctx.set_motion_speed(1.05);
            }
        }
        DispatchMode::Turn { clip, target_yaw } => {
            // Item 9: Live-track the hunter during Turn so Estrellian ALWAYS ends aimed straight at the hunter!
            if !ctx.entering_action() && ctx.character().motion_sample() > 5. && ctx.locally_owned()
            {
                let live_yaw = target(ctx).map(|(y, _, _)| y).unwrap_or(target_yaw);
                steer(ctx, live_yaw, 760.);
            }
            let seg = [MotionSegment {
                clip,
                markers: &[16, 48],
                transition: MotionSegment::ON_END,
            }];
            let mut completed = false;
            ctx.tick_motion_sequence_with(
                0,
                &seg,
                |_, _| 8.0,
                |ctx, _, _, _| {
                    port::SOUND.play_monster_at(ctx, port::SE_FOOTSTEP, ctx.character().position());
                },
                |ctx| {
                    completed = true;
                    if ctx.locally_owned() {
                        if let Some((live_yaw, _, _)) = target(ctx) {
                            steer(ctx, live_yaw, 4096.);
                        }
                    }
                    ctx.resume_emc();
                },
            );
            if !completed {
                let enraged = is_actor_enraged(ctx);
                ctx.set_motion_speed(if enraged { 1.05 } else { 0.95 });
            }
        }
    }
}

fn timeline(ctx: &MonsterContext<'_>, clip: u16, stage: u8, entering: bool) {
    use mhgu_sdk::particle::Anchor;
    let Some(keys) = port::EVENTS.get(usize::from(clip)).copied() else {
        return;
    };

    let sample = if entering {
        0.
    } else {
        ctx.character().motion_sample()
    };
    if !sample.is_finite() || sample < 0. {
        return;
    }
    let frame = sample as u16;
    let Some(first) = with_state(ctx, |s| {
        let first = match s.timeline {
            Some((last, old)) if last == clip && !entering && old <= frame => old.saturating_add(1),
            _ => 0,
        };
        s.timeline = Some((clip, frame));
        first
    }) else {
        return;
    };
    if first > frame {
        return;
    }
    if ctx.in_active_area() { g3_visuals::emit(ctx,clip,stage,first,frame); }
    if clip == CLIP_ASSEMBLE && stage == 1 && ctx.in_active_area() {
        for at in (162..300).step_by(12).rev() {
            if at >= first && at <= frame {
                if let Some(position) = ctx
                    .character()
                    .joint_position(port::FLYERS[((at - 162) / 12 % 4) as usize])
                {
                    unsafe {
                        port::effects().emit(port::FX_MOTES, Anchor::World(position, ctx.yaw()));
                    }
                }
                break;
            }
        }
    }
    for &[at, cue, route, bone, scale, phase] in keys {
        if at > frame {
            break;
        }
        if at < first || (phase != 0 && phase != u16::from(stage)) {
            continue;
        }
        if cue != 255 {
            port::SOUND.play_monster_at(ctx, cue as u8, ctx.character().position());
        }
        if route == 0 || !ctx.in_active_area() || (ctx.tail_detached() && (80..=82).contains(&bone)) {
            continue;
        }
        let mut position = if bone == 255 {
            ctx.character().position()
        } else {
            let Some(p) = ctx.character().joint_position(bone) else {
                continue;
            };
            p
        };
        if !position.iter().all(|x| x.is_finite()) {
            continue;
        }
        if bone == 255 || matches!(clip, 1 | 2) {
            if let Some(floor) = ctx.character().floor_at(position) {
                position[1] = floor + 6.;
            }
        }
        let anchor = Anchor::ScaledWorld {
            position,
            angles: [0, ctx.yaw(), 0],
            scale: f32::from(scale) * 0.01,
        };
        unsafe {
            port::effects().emit(usize::from(route), anchor);
        }
    }
}

/// Drive a single-clip action with exact incremental unwrapped yaw integration (Bug #5 fix!).
/// Zero wrapping across ±180°, zero backward snaps on CircularSlash (-361.6°) or SideFling (±219°).
fn run_single_clip(
    ctx: &mut MonsterContext<'_>,
    clip: u16,
    markers: &[u32],
    speed: f32,
    mut on_marker: impl FnMut(&mut MonsterContext<'_>, u32),
) {
    let entering = ctx.entering_action();
    timeline(ctx, clip, with_state(ctx,|s|s.stage).unwrap_or(0), entering);
    let gain = with_state(ctx, |s| {
        if entering {
            s.prev_curve_yaw = 0;
            s.claw_gain = match (clip, target(ctx)) {
                (CLIP_RIGHT_CLAW | CLIP_LEFT_CLAW, Some((_, bearing, _))) => {
                    (f32::from(bearing.unsigned_abs()) / 16384.).clamp(0.15, 1.)
                }
                _ => 1.,
            };
        }
        s.claw_gain
    })
    .unwrap_or(1.);

    if !entering && ctx.character().motion_sample().is_finite() {
        let cur_dyaw =
            (port::clip_yaw_delta(clip, ctx.character().motion_sample()) as f32 * gain) as i32;
        let delta = with_state(ctx, |s| {
            let d = cur_dyaw - s.prev_curve_yaw;
            s.prev_curve_yaw = cur_dyaw;
            d
        })
        .unwrap_or(0);
        if delta != 0 && ctx.locally_owned() {
            ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(delta as u16)));
        }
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
        |_, _| 8.0,
        |ctx, _, frame, _| on_marker(ctx, frame),
        |ctx| {
            completed = true;
            ctx.resume_emc();
        },
    );
    if !completed {
        ctx.set_motion_speed(speed);
    } else {g3_combat::clear_contact(ctx);}
}

fn approach(ctx: &mut MonsterContext<'_>) {
    const RUN: MotionSegment<'static> = MotionSegment {
        clip: CLIP_RUN,
        markers: &[8, 17, 33],
        transition: MotionSegment::ON_END,
    };
    const STRIDES: &[MotionSegment<'static>] = &[RUN, RUN, RUN];
    const WALK: &[MotionSegment<'static>] = &[MotionSegment {
        clip: CLIP_WALK,
        markers: &[30, 60, 86, 111, 137, 158, 182],
        transition: MotionSegment::ON_END,
    }];
    let entering = ctx.entering_action();
    let Some((yaw, bearing, distance)) = target(ctx) else {
        g3_combat::clear_contact(ctx);ctx.resume_emc();
        return;
    };
    let walking = with_state(ctx, |s| {
        if entering {
            s.walking = distance < 1050.;
        }
        s.walking
    })
    .unwrap_or(false);
    if distance <= if walking { 430. } else { 510. } || bearing.unsigned_abs() > 11500 {
        g3_combat::clear_contact(ctx);ctx.resume_emc();
        return;
    }
    if !entering {
        steer(ctx, yaw, 190.);
    }
    timeline(ctx, if walking { CLIP_WALK } else { CLIP_RUN }, 0, entering);
    let mut finished = false;
    ctx.tick_motion_sequence_with(
        0,
        if walking { WALK } else { STRIDES },
        |_, _| if entering { 6. } else { 2. },
        |ctx, _, _, _| {
            port::SOUND.play_monster_at(ctx, port::SE_FOOTSTEP, ctx.character().position());
        },
        |ctx| {
            finished = true;
            g3_combat::clear_contact(ctx);ctx.resume_emc();
        },
    );
    if !finished {
        ctx.set_motion_speed(1.);
    }
}

fn sequence_blend(ctx:&MonsterContext<'_>,clip:u16)->f32 {
    with_state(ctx,|s|{s.active_seq_clip=clip;s.timeline=None;});
    if matches!(clip,3|4) {3.}else{5.}
}
fn sequence_fx(ctx:&MonsterContext<'_>,stage:u8){
    let (clip,first)=with_state(ctx,|s|(s.active_seq_clip,s.timeline.is_none())).unwrap_or_default();
    timeline(ctx,clip,stage,first);
}
#[inline(never)]
fn tick_combat_action(ctx: &mut MonsterContext<'_>, slot: u8, stage: u8) {
    if ctx.entering_action() && matches!(slot,128|141|153) {
        with_state(ctx,|s|s.roar_step=0);
    }
    let enraged = is_actor_enraged(ctx);
    g3_combat::combat_contacts(ctx,slot);
    let speed = stage_speed(stage, enraged);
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
    if ctx.locally_owned() && !ctx.entering_action() && matches!(slot,130|144) && ctx.character().motion_sample()<28. {
        if let Some((yaw,_,_))=target(ctx) {steer(ctx,yaw,430.);}
    }
    match slot {
        128 => {
            // Opening: ALWAYS start with Stroll (`CLIP_WALK`), followed immediately by Rearing Roar
            // (`CLIP_FORMATION_A`) with Normal Roar hitbox (`HDE_ROAR_SMALL`, 0.133s, 50m) + local
            // ground ring (`FX_ROAR_WAVE`), locked to the discovered hunter's direction!
            const OPENING_SEQ: &[MotionSegment<'static>] = &[
                MotionSegment {
                    clip: CLIP_WALK,
                    markers: &[30, 60, 86, 111, 137, 158, 182],
                    transition: MotionSegment::ON_END,
                },
                MotionSegment {
                    clip: CLIP_FORMATION_A,
                    markers: &[ROAR_HIT],
                    transition: MotionSegment::ON_END,
                },
            ];
            let entering = ctx.entering_action();
            let hunters = ctx.hunters_in_area();
            let already_started = with_state(ctx, |s| s.opening_done).unwrap_or(false);
            if !already_started {
                if let Some(hslot) = hunters.iter().position(Option::is_some) {
                    with_state(ctx, |s| {
                        s.opening_done = true;
                        s.opening_yaw = target(ctx)
                            .map(|(y, _, _)| y)
                            .unwrap_or_else(|| Angle::from_units(ctx.yaw()));
                    });
                    if ctx.locally_owned() {
                        ctx.track_hunter(hslot as u8);
                        ctx.engage_hunter(hslot as u8);
                    }
                    ctx.restart_motion_sequence();
                } else {
                    let seg = [MotionSegment {
                        clip: CLIP_IDLE,
                        markers: &[],
                        transition: MotionSegment::ON_END,
                    }];
                    ctx.tick_motion_sequence_with(0, &seg, |_, _| 5.0, |_, _, _, _| {}, |ctx| {
                        ctx.restart_motion_sequence();
                    });
                    ctx.set_motion_speed(1.0);
                    return;
                }
            } else if entering {
                ctx.resume_emc();
                return;
            }
            if !entering && ctx.locally_owned() {
                if let Some(locked_yaw) = with_state(ctx, |s| s.opening_yaw) {
                    steer(ctx, locked_yaw, 420.);
                }
            }
            let mut completed = false;
            ctx.tick_motion_sequence_with(
                0,
                OPENING_SEQ,
                sequence_blend,
                |ctx, clip, frame, _| {
                    if clip == CLIP_WALK {
                        port::SOUND.play_monster_at(
                            ctx,
                            port::SE_FOOTSTEP,
                            ctx.character().position(),
                        );
                    } else if clip == CLIP_FORMATION_A && frame == ROAR_HIT && claim_roar(ctx, false) {
                        roar(ctx,false);
                    }
                },
                |ctx| {
                    completed = true;
                    ctx.resume_emc();
                },
            );
            if !completed {
                sequence_fx(ctx,stage);
                ctx.set_motion_speed(1.0);
            }
        }
        129 | 151..=153 => tick_dispatcher(ctx,slot),
        146 | 147 => {
            let end = [76., 56., 38.][stage.min(2) as usize];
            if !ctx.entering_action() && ctx.character().motion_sample() >= end {
                ctx.resume_emc();
            } else {
                run_single_clip(ctx, CLIP_IDLE, &[], 1., |_, _| {});
            }
        }
        130 => run_single_clip(ctx,CLIP_FORMAL_BITE,&[],speed,|_,_|{}),
        131 => run_single_clip(ctx,CLIP_RIGHT_CLAW,&[],speed,|_,_|{}),
        132 => run_single_clip(ctx,CLIP_LEFT_CLAW,&[],speed,|_,_|{}),
        133 => {
            let chain=[
                MotionSegment{clip:CLIP_BACK_TAIL_1,markers:&[],transition:78},
                MotionSegment{clip:CLIP_BACK_TAIL_2,markers:&[11,52],transition:MotionSegment::ON_END},
            ];
            let mut done=false;
            ctx.tick_motion_sequence_with(0,&chain,sequence_blend,|ctx,_,_,_|{
                port::SOUND.play_monster_at(ctx,port::SE_BODY_WHOOSH,ctx.character().position());
            },|ctx|{done=true;g3_combat::clear_contact(ctx);ctx.resume_emc();});
            if !done {
                sequence_fx(ctx,stage);
                if with_state(ctx,|s|s.active_seq_clip)==Some(CLIP_BACK_TAIL_2)
                    && ctx.locally_owned() && ctx.character().motion_sample()>=98. {
                    g3_combat::clear_contact(ctx);ctx.resume_emc();
                }else{ctx.set_motion_speed(speed);}
            }
        }
        134 | 135 => {
            if ctx.entering_action() {
                begin_blade_volley(ctx, stage, slot);
            }
            let clip = if slot == 134 {
                CLIP_SIDE_FLING_L
            } else {
                CLIP_SIDE_FLING_R
            };
            let markers = if slot == 134 {
                port::MARKERS_134
            } else {
                port::MARKERS_135
            };
            run_single_clip(ctx, clip, markers, speed, |ctx, frame| {
                launch_blades(ctx, stage, slot, frame);

            });
        }
        136 => {
            if ctx.entering_action() {
                begin_blade_volley(ctx, stage, slot);
            }
            run_single_clip(
                ctx,
                CLIP_CIRCULAR_SLASH,
                port::MARKERS_136,
                speed,
                |ctx, frame| {
                    launch_blades(ctx, stage, slot, frame);
                    if frame == 169 && stage == 2 {
                        order_dives(ctx, stage, 4);
                    }
                },
            );
        }
        137 => run_single_clip(ctx,CLIP_RUSH_DRIFT,&[],speed,|_,_|{}),
        138 => {
            g3_combat::pursuit(ctx,false);
            run_single_clip(ctx,CLIP_RUSH_THUMP,&[81],speed,|ctx,_|{
                port::SOUND.play_monster_at(ctx,port::SE_LANDING,ctx.character().position());
            });
        }
        139 => {
            if ctx.entering_action() {begin_blade_volley(ctx,stage,139);}
            g3_combat::pursuit(ctx,true);
            run_single_clip(
                ctx,
                CLIP_JUMP_PRESSURE,
                port::MARKERS_139,
                speed,
                |ctx, frame| {
                    launch_blades(ctx, stage, 139, frame);
                    if frame == 204 {
                        // Item 8: Strictly SINGLE-HIT ground slam (12f crisp guardable AoE)!
                        let impact = ctx.world_offset([0.0, 60.0, 100.0]);
                        area_impact(ctx, HDE_JUMP_SLAM, impact, 1.1);
                        if stage == 2 {
                            order_dives(ctx, stage, 3);
                        }
                    }
                },
            );
        }
        149 => {
            // BackBite (149 — 转头二连咬 / em013_backattack.caf, 311f @60Hz)!
            // Item 9: Pure unclamped MH_ROOT + clip_yaw_delta with ZERO competing `steer()`
            // so the 180° turnaround double bite stays 100% locked with zero wrong-direction drift!
            let sample = ctx.character().motion_sample();
            let bite_speed = if sample.is_finite() && sample < 84.0 {
                1.0
            } else {
                speed.max(1.0)
            };
            run_single_clip(
                ctx,
                CLIP_BACK_BITE,
                &[48, 84, 119],
                bite_speed,
                |ctx, frame| match frame {
                    48 => {
                        port::SOUND.play_monster_at(
                            ctx,
                            port::SE_BODY_WHOOSH,
                            ctx.character().position(),
                        );
                    }
                    84 | 119 => {
                        port::SOUND.play_monster_at(
                            ctx,
                            port::SE_BODY_WHOOSH,
                            ctx.character().position(),
                        );
                    }
                    _ => {}
                },
            );
        }
        140 => {
            run_single_clip(ctx, CLIP_JUMP_BACK, &[36], speed, |ctx, frame| {
                if frame == 36 {
                    let count = if stage >= 2 { 3 } else { 2 };
                    if stage<2 {order_dives(ctx, stage, count);}
                }
            });
        }
        141 => {
            run_single_clip(ctx, CLIP_FORMATION_A, &[ROAR_HIT,SIEGE_SEND], 1.0, |ctx,frame| {
                if frame == ROAR_HIT {
                    if ctx.kind() != port::CAL_SPECIES {
                        roar(ctx, false);
                    } else if with_state(ctx, |s| {
                        if s.roar_step != 0 { return false; }
                        s.roar_step = 1;
                        s.tactics.block_siege();
                        true
                    }).unwrap_or(false) {
                        // Arm the original send marker without a roar contact.
                        port::SOUND.play_monster_at(ctx, port::SE_BODY_WHOOSH, ctx.character().position());
                    }
                }
                if frame==SIEGE_SEND && with_state(ctx,|s|{
                    if s.roar_step!=1 {return false}
                    s.roar_step=2;
                    if ctx.kind()==port::CAL_SPECIES {s.tactics.launched();}
                    true
                })==Some(true) {hatchlings::command(ctx,4,true,false);}
            });
        }
        142 => {
            // Item 2 & 3 (星羽蝶召唤): Strolling walk (`CLIP_WALK`) that spawns 3 Starlight Butterflies
            // in a single cast (at frames 36, 92, 148, clamped cleanly to global max cap = 5)!
            if !ctx.entering_action() && ctx.locally_owned() {
                if let Some((yaw, _, _)) = target(ctx) {
                    steer(ctx, yaw, 120.);
                }
            }
            run_single_clip(
                ctx,
                CLIP_WALK,
                &[30, 36, 60, 86, 92, 111, 137, 148, 158, 182],
                1.0,
                |ctx, frame| {
                    if matches!(frame, 36 | 92 | 148) {
                        hatchlings::summon_one_up_to(ctx,4);
                        if ctx.in_active_area() {
                            let mut p = ctx.character().position();
                            p[1] += 150.0;
                            unsafe {
                                port::effects().emit(
                                    port::FX_MOTES,
                                    mhgu_sdk::particle::Anchor::World(p, ctx.yaw()),
                                );
                            }
                        }
                    } else {
                        port::SOUND.play_monster_at(
                            ctx,
                            port::SE_FOOTSTEP,
                            ctx.character().position(),
                        );
                    }
                },
            );
        }
        143 => approach(ctx),
        144 => {
            if !ctx.entering_action() && ctx.locally_owned() && target(ctx).is_none_or(|(_,b,d)| d<if stage==0{250.}else{800.} || b.unsigned_abs()>10923) {
                g3_combat::clear_contact(ctx);ctx.resume_emc();return;
            }
            const DASH: &[MotionSegment<'static>] = &[
                MotionSegment {
                    clip: CLIP_DASH_START,
                    markers: &[8],
                    transition: MotionSegment::ON_END,
                },
                MotionSegment {
                    clip: CLIP_DASH_LOOP,
                    markers: &[3, 24],
                    transition: MotionSegment::ON_END,
                },
            ];
            let mut finished = false;
            ctx.tick_motion_sequence_with(
                0,
                DASH,
                sequence_blend,
                |ctx, _, _, _| {
                    port::SOUND.play_monster_at(ctx,port::SE_FOOTSTEP,ctx.character().position());
                },
                |ctx| {
                    finished = true;
                    g3_combat::clear_contact(ctx);
                    ctx.resume_emc();
                },
            );
            if !finished {
                sequence_fx(ctx,stage);
                ctx.set_motion_speed(if enraged { 1.1 } else { 1.0 });
            }
        }
        145 => {
            let clip=branch_clip(ctx,slot);
            run_single_clip(ctx, clip, &[24, 64, 110], speed, |ctx, _| {
                port::SOUND.play_monster_at(ctx, port::SE_FOOTSTEP, ctx.character().position());
            });
        }
        148 => {
            // Item 9: SideHop (侧跳修正位置) — preserve full MH_ROOT lateral jump travel while
            // dynamically steering yaw toward the live hunter instead of applying raw +80°/-90°
            // yaw_curve so Estrellian ALWAYS lands facing dead-on at the hunter!
            let entering = ctx.entering_action();
            let clip=branch_clip(ctx,slot);
            let sample = ctx.character().motion_sample();
            if !entering && sample.is_finite() && (10.0..=110.0).contains(&sample) && ctx.locally_owned() {
                if let Some((live_yaw, _, _)) = target(ctx) {
                    steer(ctx, live_yaw, 720.);
                }
            }
            timeline(ctx,clip,stage,entering);
            let seg = [MotionSegment {
                clip,
                markers: &[16, 62],
                transition: MotionSegment::ON_END,
            }];
            let mut completed = false;
            ctx.tick_motion_sequence_with(
                0,
                &seg,
                |_, _| 8.0,
                |ctx, _, frame, _| {
                    let cue = if frame == 16 {
                        port::SE_BODY_WHOOSH
                    } else {
                        port::SE_LANDING
                    };
                    port::SOUND.play_monster_at(ctx, cue, ctx.character().position());
                },
                |ctx| {
                    completed = true;
                    if ctx.locally_owned() {
                        if let Some((live_yaw, _, _)) = target(ctx) {
                            steer(ctx, live_yaw, 4096.);
                        }
                    }
                    ctx.resume_emc();
                },
            );
            if !completed {
                ctx.set_motion_speed(speed.max(0.95));
            }
        }
        150 | 154 => {
            // ThreatRoar (威吓低吼 — Awe / em013_31):
            // - Item 1: At roar peak (frame 10), command all live Starlight Butterflies to harass hunters!
            // - Item 12: When invoked to exit Stage 3 Rage (after 90s), leave Rage upon completion!
            timeline(ctx,CLIP_ROAR,stage,ctx.entering_action());
            let seg = [MotionSegment {
                clip: CLIP_ROAR,
                markers: &[10],
                transition: MotionSegment::ON_END,
            }];
            let mut completed = false;
            ctx.tick_motion_sequence_with(
                0,
                &seg,
                |_, _| 8.0,
                |ctx, _, frame, _| {
                    if frame == 10 {
                        // Clip 9 already plays the threat voice at sample 11.
                        if slot!=154 {hatchlings::command(ctx,2,false,true);}
                    }
                },
                |ctx| {
                    completed = true;
                    let was_exiting = with_state(ctx, |s| {
                        let ex = slot==154;
                        if ex {s.status_back=true; s.tactics.interrupt();}
                        if ex {
                            s.rage_active = false;
                            s.rage_timer = 0.0;
                            s.rage_dmg_accum = 0;
                            s.rage_fly_kills = 0;
                            s.rage_pending_exit = false;
                            s.rage_exiting_now = false;
                            s.rage_zones_applied = false;
                        }
                        ex
                    })
                    .unwrap_or(false);
                    if was_exiting {
                        ctx.end_enrage();
                        let st = with_state(ctx, |s| { s.applied_zone_stage = s.stage.min(1); s.stage.min(1) }).unwrap_or(1);
                        apply_estrellian_stage_zones(ctx, st);
                    }
                    ctx.resume_emc();
                },
            );
            if !completed {
                ctx.set_motion_speed(1.0);
            }
        }
        _ => {
            ctx.resume_emc();
        }
    }
}

extern "C" fn on_damage_queued(ctx: &MonsterContext<'_>, part: u8, amount: i32) {
    if !port::boss(ctx.kind()) || amount <= 0 || part >= 8 || !ctx.locally_owned() {
        return;
    }
    let action = ctx.current_action();
    let in_cc = is_high_cc_action(action);
    let sample = ctx.character().motion_sample();
    let in_air = compute_is_airborne(action, sample);
    with_state(ctx, |s| {
        s.in_air = in_air;
        s.stagger.on_damage(part, amount, in_cc, in_air);
        // Item 12: Stage 3 non-enraged cumulative damage -> Rage at 1500 dmg!
        if s.stage==1 && !s.rage_active && !s.rage_pending_enter {
            s.rage_dmg_accum = s.rage_dmg_accum.saturating_add(amount);
            if s.rage_dmg_accum >= RAGE_DAMAGE_THRESHOLD {
                s.rage_pending_enter = true;
            }
        }
    });
}

extern "C" fn on_reaction_enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    with_state(ctx, |s| {
        if is_control_slot(action.slot) {
            s.control = ControlState::default();
            s.stagger.cancel_active();
            s.active_stagger_kind = None;
        }
    });
}

unsafe extern "C" fn on_event(_ctx: &mut MonsterContext<'_>, _ev: BehaviorEvent) {
    // Part thresholds and escalations are driven authoritatively by `on_damage_queued` + `StaggerTracker`.
}

unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    apply_stage_visibility(ctx, 0, false, false);
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    port::select(ctx.kind());
    g3_link::clear();
    hatchlings::reset_flock();
    hatchlings::sync_boss_state(ctx,0,true,0);
    unsafe {
        port::effects().preload();
        port::SOUND.preload();
    }
    ACTORS.with(|actors| {
        for slot in actors {
            if slot
                .as_ref()
                .is_some_and(|s| s.actor == ctx.actor_address())
            {
                *slot = None;
            }
        }
    });
    apply_stage_visibility(ctx, 0, false, false);
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    // Item 1: Safely remove any slain Starlight Butterflies from `sEnemy` & `cUnit` (zero corpse residue).
    hatchlings::drain_pending_removals();
    port::select(ctx.kind());
    if action.group!=3 || ctx.entering_action() || ctx.health().0<=0 || ride_action(action) {
        g3_combat::clear_contact(ctx);
    }
    if ctx.locally_owned(){with_state(ctx,|s|s.replica.release_guest());}
    if !ride_action(action)||ctx.health().0<=0{clear_ride(ctx);}
    with_state(ctx,|s|{
        if ctx.kind()==port::CAL_SPECIES {s.tactics.advance(scene_frames());}
        if let Some((_,ref mut left))=s.howl{
            *left-=scene_frames().clamp(0.,3.);
            if *left<=0.||action.group!=3||!matches!(action.slot,128|141|153)||!ctx.in_active_area() {s.howl=None;}
        }
        if action.group!=3||matches!(action.slot,160..=162) {s.tactics.interrupt();}
    });

    if action.group == 11 || ctx.health().0 <= 0 {
        ctx.end_enrage();
        apply_estrellian_stage_zones(ctx, 0);
        let (stage, mut swarm) = with_state(ctx, |s| {
            s.rage_active = false;
            s.rage_pending_enter = false;
            s.rage_pending_exit = false;
            s.rage_exiting_now = false;
            s.rage_zones_applied = false;
            (s.stage, core::mem::take(&mut s.swarm))
        })
        .unwrap_or_default();
        swarm.clear(ctx);
        hatchlings::sync_boss_state(ctx,0,false,stage);
        update_blades(ctx, stage, true);
        wing_aura(ctx, 0);
        apply_stage_visibility(ctx, stage, true, false);
        if action.group == 11 {
            slain::tick(ctx, action.slot);
        }
        return;
    }

    // Track airborne state & detect if an external transition interrupted a stagger cleanly
    let sample = ctx.character().motion_sample();
    let in_air = compute_is_airborne(action, sample);
    with_state(ctx, |s| {
        if action.group!=10 {s.control=ControlState::default();}
        if s.last_action.group == 10 && action.group != 10 && s.active_stagger_kind.is_some() {
            s.active_stagger_kind = None;
            s.stagger.finish_reaction();
        }
        s.last_action = action;
        s.in_air = in_air;
    });

    let dt=scene_frames().clamp(0.,3.);
    g3_link::advance(ctx,dt);
    let stage=with_state(ctx,|s|s.stage).unwrap_or(0);
    let formation=match (action.group,action.slot) {
        (3,128) if with_state(ctx,|s|s.active_seq_clip)==Some(CLIP_FORMATION_A)=>24,
        (3,141|153)=>24,
        (3,151|152)=>11,
        _=>0
    };
    hatchlings::sync_boss_state(ctx,formation,true,stage);
    if ride_action(action) {
        update_blades(ctx,stage,true);
        tick_ride(ctx,action,dt,stage);
        return
    }
    let travelling = ctx.emc_table() == 2
        || matches!(action.group, 1 | 2)
        || (action.group == 3 && matches!(action.slot, 160..=162));
    if !travelling && !is_high_cc_action(action) {refresh_engagement(ctx);}
    if ctx.locally_owned() && !travelling && stage==2 && action.group==3 {
        let cap=with_state(ctx,|s|{
            s.refill_cd=(s.refill_cd-dt).max(0.);
            if s.refill_cd>0.||s.refill==0{return 0}
            s.refill_cd=7.;
            s.refill
        }).unwrap_or(0);
        if cap>0 && !hatchlings::summon_one_up_to(ctx,cap as usize) {with_state(ctx,|s|s.refill=0);}
    }
    let zone_stage = if stage >= 2 { 2 } else { stage };
    let need_stage_zones = with_state(ctx, |s| {
        if s.applied_zone_stage != zone_stage {
            s.applied_zone_stage = zone_stage;
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if need_stage_zones {
        apply_estrellian_stage_zones(ctx, zone_stage);
    }
    if ctx.locally_owned() {
        let fly_kills = hatchlings::take_player_kills();
        let (rage_active, need_zone_sync) = with_state(ctx, |s| {
            if stage==1 && !s.rage_active && !s.rage_pending_enter && fly_kills > 0 {
                s.rage_fly_kills = s.rage_fly_kills.saturating_add(fly_kills);
                if s.rage_fly_kills >= RAGE_FLY_KILL_THRESHOLD {
                    s.rage_pending_enter = true;
                }
            }
            if s.rage_active && !s.rage_exiting_now {
                s.rage_timer = (s.rage_timer - dt).max(0.0);
                if s.rage_timer <= 0.0 {
                    s.rage_pending_exit = true;
                }
            }
            let sync = s.rage_zones_applied != s.rage_active;
            if sync {
                s.rage_zones_applied = s.rage_active;
            }
            (s.rage_active, sync)
        })
        .unwrap_or((false, false));
        if need_zone_sync {
            apply_estrellian_stage_zones(ctx, if rage_active { 2 } else { stage.min(1) });
        }
        if rage_active && ctx.is_enraged() && ctx.enrage_frames() < 120.0 {
            // Keep GU native rage alive until our 90s timer + ThreatRoar (150) finishes cleanly!
            ctx.extend_enrage(120.0);
        }
    }

    let forced_tail = update_tail_and_breaks(ctx, action);
    if forced_tail {
        g3_combat::clear_contact(ctx);
        return;
    }

    // Fire queued custom stagger (Rules 2-6) immediately if not in higher CC!
    let pending_stagger = with_state(ctx, |s| s.stagger.pending_trigger.is_some()).unwrap_or(false);
    if pending_stagger && ctx.locally_owned() && !is_high_cc_action(action) {
        g3_combat::clear_contact(ctx);
        ctx.request_action(ActionId::new(10, 7), TransitionMode::Interrupt);
        return;
    }

    let assembling=travelling || (action.group==3 && matches!(action.slot,151|152));
    let sleeping = action == ActionId::new(10, 30);

    // Item 11: Keep already-landed Stage-2 feathers ticking through staggers so their 2s blast/hatch fires!
    update_blades(ctx, stage, stage != 1 || assembling);
    update_swarm(ctx, action, stage, sleeping);
    apply_stage_visibility(ctx, stage, false, sleeping);
    g3_link::missing(ctx);
    wing_aura(ctx, if sleeping { 0 } else { stage });

    if tick_reactions(ctx, action) {
        return;
    }

    if action.group == 3 {
        tick_combat_action(ctx, action.slot, stage);
        if ctx.locally_owned() && !travelling {g3_combat::send_body(ctx,action.slot,dt);}
    } else if matches!(action.group, 1 | 2) {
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
        run_single_clip(ctx, CLIP_RUN, &[], 1.0, |_, _| {});
    } else {
        run_single_clip(ctx, CLIP_IDLE, &[], 1.0, |_, _| {});
    }
}

static READY: AtomicBool = AtomicBool::new(false);

/// Self-contained fallback hook on GU `0x9d6f8` (`uEnemy::queueDamage`) when the installed `0-mhgu-sdk`
/// does not yet publish `mhgu::MonsterDamageQueued` (`MDQ1`), ensuring 6-state part staggers and
/// 1500-damage Rage triggers work on ALL `0-mhgu-sdk` versions!
#[forge::hook(offset = 0x9d6f8)]
unsafe fn fallback_queue_damage(actor: u32, part: u32, amount: i32, mode: i32) -> i32 {
    let accepted = original!(actor, part, amount, mode);
    if accepted <= 0 || part >= 8 {
        return accepted;
    }
    let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return accepted;
    };
    if !ctx.locally_owned() {
        return accepted;
    }
    let kind = ctx.kind();
    if port::boss(kind) {
        on_damage_queued(&ctx, part as u8, accepted);
    } else if kind == port_u02::SPECIES {
        arbiter::on_damage_queued(&ctx, part as u8, accepted);
    }
    accepted
}

/// Self-contained fallback hook on GU `0xc0528` (`uEnemy::refreshAttackRate`) when the installed `0-mhgu-sdk`
/// does not yet publish `mhgu::MonsterAttackRateBonus`, ensuring Estrellian's `1.1x` enraged damage and
/// Arbiter Estrellian's `1.02^N` butterfly × `1.1x` enraged damage work on ALL `0-mhgu-sdk` versions!
#[forge::hook(offset = 0xc0528)]
unsafe fn fallback_refresh_attack_rate(actor: u32) -> u32 {
    let result = original!(actor);
    if let Some(ctx) = unsafe { MonsterContext::from_raw(actor) } {
        let kind = ctx.kind();
        let bonus = if port::boss(kind) {
            on_attack_rate_bonus(&ctx)
        } else if kind == port_u02::SPECIES {
            arbiter::on_attack_rate_bonus(&ctx)
        } else {
            0.0
        };
        if bonus.is_finite() && bonus != 0.0 {
            unsafe {
                let status = (actor.wrapping_add(5160) as *const u32).read();
                if status != 0 {
                    let rate = status.wrapping_add(900) as *mut f32;
                    rate.write((rate.read() + bonus).max(0.0));
                }
            }
        }
    }
    result
}

/// Prevent Estrellian's own butterflies (`em113_01` / `em113_03` / `em113_05`) from dealing
/// friendly-fire damage or triggering stagger on Estrellian bosses (`em113_00` / `em113_02` / `em113_04`),
/// and prevent boss attacks from friendly-firing its own butterflies, while preserving normal
/// monster-vs-monster interactions with unrelated species.
#[forge::hook(offset = 0x174c0c)]
unsafe fn block_em113_friendly_fire(mgr: u32, hit: u32, defender: u32, pos: u32, arg4: u32) -> u32 {
    if hit != 0 && defender != 0 {
        let def_base = unsafe { MonsterContext::from_raw(defender) }.map(|c| c.kind().0 & 0xff);
        if def_base == Some(113) {
            let owner_type = unsafe { *((hit + 0x10) as *const u8) };
            let attacker = if owner_type == 3 {
                unsafe { *((hit + 0x0c) as *const u32) }
            } else if unsafe { *((hit + 0x6e) as *const u8) } == 3 {
                unsafe { *((hit + 0x70) as *const u32) }
            } else {
                0
            };
            if attacker != 0
                && unsafe { MonsterContext::from_raw(attacker) }.map(|c| c.kind().0 & 0xff) == Some(113)
            {
                return 0;
            }
        }
    }
    original!(mgr, hit, defender, pos, arg4)
}

pub extern "C" fn bind() {
    if READY.load(Ordering::Acquire) {
        return;
    }
    if let Err(error) = mhfz_sdk::monster::register_port(&DEFINITION) {
        forge::log::prelude::error!("estrellian species register failed: {error:?}");
        return;
    }
    let base = forge::mem::text_addr();
    forge::install_hook!(base, circular_slash_guard_direction);
    forge::install_hook!(base, block_em113_friendly_fire);
    hatchlings::register();
    arbiter::register();
    map_icon::install();
    battle_music::install();
    gear::install();
        helm::install();
    arbiter_set::install();
    progress::install();
    arbiter_entry::install();
    READY.store(true, Ordering::Release);
}

pub extern "C" fn register_desert() {
    use mhgu_sdk::stage::{MapId, StageManager};
    if let Some(stages) = StageManager::current() {
        let _ = stages.register(MapId(91), 12, [
            Some(c"旧砂漠【夜】"), Some(c"Dunes (Night)"),
            Some(c"Dunes (nuit)"), Some(c"Dunas (noche)"),
            Some(c"Dünen (Nacht)"), Some(c"Dune (notte)"),
            Some(c"구사막 (밤)"), Some(c"舊沙漠【夜】"), Some(c"旧沙漠【夜】"),
        ]);
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    mhgu_sdk::stage::when_ready(register_desert);
    mhgu_sdk::monster::when_ready(bind);
}
