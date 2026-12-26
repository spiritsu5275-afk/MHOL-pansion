#![no_std]
extern crate alloc;
mod ai;
mod audio;
mod claw_data;
mod crystals;
mod field;
mod fx_bank;
mod gear;
mod icicles;
mod link;
mod map_icon;
mod port;
mod progress;
mod slain;
mod unit;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    archive,
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    geometry::{Angle, Bearing},
    monster::{
        ActionDecision, ActionId, TransitionMode, ailments, behavior,
        context::{MonsterContext, MotionSegment},
        species,
    },
    sync::Shared,
};

const CLIP_DIE: u16 = 8;
const EMC_COMBAT_STATE: u8 = 1;
struct Clip {
    warning: u32,
    blend: f32,
    yaw: &'static [i32],
    markers: &'static [u32],
    rows: &'static [i16],
}
include!("data.rs");
include!("registration.rs");
include!("mount.rs");
include!("reaction.rs");
include!("surface.rs");
include!("controller.rs");
#[derive(Default)]
struct Brain {
    audio: audio::Cursor,
    fx_clip: u16,
    fx_sample: f32,
    shimmer_cd: f32,
    ride: Ride,
    death: slain::Death,
    engaged_area: Option<u8>,
    opening: bool,
    ai: ai::State,
    hate: field::Threat,
    flight: Option<field::Flight>,
    volley: crystals::Volley,
    icicles: icicles::IcicleRain,
    replica: link::BodyLink,
    synced_injury: Option<u16>,
    synced_rate: Option<f32>,
    synced_moving: bool,
    injury: u16,
    preview: u16,
    curve: i32,
    sample: f32,
    action_age: f32,
    clip: u16,
    react: u16,
    duration: f32,
    elapsed: f32,
    stagger: i32,
    flinch: bool,
    rage: i32,
    hp_before: Option<u32>,
    hp_loss: u32,
    fury: f32,
    native_retry: f32,
    native_started: bool,
    stagger_lock: f32,
    guard: bool,
    spent: bool,
    counter: bool,
    breaks: [i32; 3],
}
struct Entry {
    actor: u32,
    spawn: MonsterSpawn,
    b: Brain,
}
static ACTORS: Shared<[Option<Entry>; 10]> = Shared::new([const { None }; 10]);
fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut Brain) -> R) -> Option<R> {
    let slot = ctx.roster_slot()?;
    let actor = ctx.actor_address();
    let spawn = ctx.spawn();
    let (old, out) = ACTORS.with(|a| {
        let x = a.get_mut(slot)?;
        let old = if x
            .as_ref()
            .is_some_and(|e| e.actor != actor || e.spawn != spawn)
        {
            x.take()
        } else {
            None
        };
        let e = x.get_or_insert_with(|| Entry {
            actor,
            spawn,
            b: Brain::default(),
        });
        Some((old, f(&mut e.b)))
    })?;
    drop(old);
    Some(out)
}

static READY: AtomicBool = AtomicBool::new(false);
extern "C" fn bind() {
    if READY.swap(true, Ordering::AcqRel) {
        return;
    }
    if !CEANATAUR_ONLY
        && !archive::bind(archive::Route {
            namespace: c"em151_fx",
            archive: cr"arc\mhol\em151_fx",
            dependency: None,
        })
    {
        forge::log::prelude::error!("em151 fx archive unavailable");
    }
    if let Err(e) = mhfz_sdk::monster::register_port(&DEFINITION) {
        forge::log::prelude::error!("em151 register {e:?}");
        return;
    }
    // GU's observer runs after settlement. Protection must run before queueDamage.
    let base = forge::mem::text_addr();
    forge::install_hook!(base, fallback_queue_damage);
    forge::install_hook!(base, credit);
    if CEANATAUR_ONLY {
        gear::install_scene_cleanup();
    } else {
        progress::install();
        gear::install();
    }
    link::install_pose_sync();
    if !AOI_ONLY {
        let terrain_code = unsafe { *((base + 0xa6298) as *const u32) };
        if (terrain_code >> 16) == 0xe92d || terrain_code == 0xe51ff004 {
            forge::install_hook!(base, terrain_correction_guard);
        }
    }
}
#[forge::hook(offset = 0xa6298)]
unsafe fn terrain_correction_guard(actor: u32) {
    if let Some(mut ctx) = unsafe { MonsterContext::from_raw(actor) }
        && is_crab(&ctx)
        && kind(&ctx) < 2
        && with_state(&ctx, |s| s.flight.is_some_and(|f| f.lifted)) == Some(true)
    {
        ctx.suppress_terrain_correction();
    }
    original!(actor);
}
#[forge::entry]
fn start() {
    map_icon::install();
    mhgu_sdk::monster::when_ready(bind);
}
#[forge::hook(offset = 0x9d6f8)]
unsafe fn fallback_queue_damage(actor: u32, part: u32, amount: i32, mode: i32) -> i32 {
    if amount > 0
        && part < 8
        && let Some(ctx) = unsafe { MonsterContext::from_raw(actor) }
        && is_crab(&ctx)
        && ctx.locally_owned()
        && with_state(&ctx, |s| {
            if s.guard {
                s.counter = true;
                return true;
            }
            s.ai.immune || (part == 6 && s.ai.broken)
        }) == Some(true)
    {
        return 0;
    }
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
    if is_crab(&ctx) {
        on_damage_queued(&ctx, part as u8, accepted);
    }
    accepted
}

fn is_crab(ctx: &MonsterContext<'_>) -> bool {
    if AOI_ONLY {
        ctx.kind() == port::SPECIES2
    } else if CEANATAUR_ONLY {
        [port::SPECIES0, port::SPECIES1].contains(&ctx.kind())
    } else {
        [port::SPECIES0, port::SPECIES1, port::SPECIES2].contains(&ctx.kind())
    }
}
// 9DD40 receives hunter kind and roster index independently of merged part damage.
#[forge::hook(offset = 0x9dd40)]
unsafe fn credit(actor: u32, source: u32, slot: u32, amount: i32, mode: i32) -> u32 {
    if amount > 0
        && source == 0
        && slot < 4
        && let Some(ctx) = unsafe { MonsterContext::from_raw(actor) }
        && is_crab(&ctx)
        && ctx.locally_owned()
    {
        let blocked = with_state(&ctx, |s| {
            if s.guard {
                s.counter = true;
                s.hate.guard(slot as usize);
                return true;
            }
            if s.ai.immune {
                return true;
            }
            s.hate.add(slot as usize, amount);
            false
        });
        if blocked == Some(true) {
            return 0;
        }
    }
    original!(actor, source, slot, amount, mode)
}
