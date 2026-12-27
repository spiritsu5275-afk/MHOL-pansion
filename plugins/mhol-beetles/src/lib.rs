#![no_std]
extern crate alloc;
mod battle_music;
mod cannon;
mod contact;
mod charge;
mod funnel;
mod gear;
mod link;
mod motion_fx;
mod melee;
mod ol;
mod port;
mod progress;
mod slain;
mod spheres;
mod shield;
mod storm;
mod sweep;
mod takeoff;
mod unit;
mod yaw;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    archive,
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    geometry::{Angle, Bearing},
    monster::{
        ActionDecision, ActionId, TransitionMode, ailments, behavior,
        context::{MonsterContext, MotionSegment},
        hit, species,
    },
    particle::{Anchor, BankSource as Bank},
    sync::Shared,
};
fn sound_bank(ctx: &MonsterContext<'_>) -> &'static mhgu_sdk::sound::Bank {
    if red(ctx) { &port::SCARLET_SOUND } else { &port::SOUND }
}
const EMC_COMBAT_STATE: u8 = 1;
const CLIP_DIE: u16 = 8;
const LONG_HORN_DAMAGE: i32 = 7_500;
type Point = [f32; 3];
static FX: Bank = Bank::new(cr"effect\em149_fx\bank", include_bytes!("routes.bin"));
// Equipment also works in hunts without either monster.
fn gear_fx(k: usize, p: Point, y: u16) {
    unsafe { FX.emit(k, Anchor::World(p, y)) }
}
static BLUE: Bank = Bank::new(cr"effect\pel\em\em149_00u",include_bytes!("storm_routes.bin"));
static RED: Bank = Bank::new(cr"effect\pel\em\em149_01u",include_bytes!("storm_routes.bin"));
fn effects(ctx: &MonsterContext<'_>) -> &'static Bank {
    if red(ctx) { &RED } else { &BLUE }
}
fn fx(ctx: &MonsterContext<'_>, k: usize, p: Point, y: u16) {
    if ctx.in_active_area() { unsafe { effects(ctx).emit(k, Anchor::World(p,y)) } }
}
// Generated from the OL Facing field, in native selector order.
fn surface_mask(route: usize) -> u32 {
    let data = include_bytes!("surface.bin");
    data.as_chunks::<4>().0.get(route).copied().map(u32::from_le_bytes).unwrap_or(0)
}

// Ground marks and airborne impact flashes share a bank and a horizontal
// position. Only the ground marks follow the floor. Their EFL adds 5 cm.
fn burst_layers(bank: &'static Bank, route: usize, p: Point, yaw: u16, floor: f32) {
    let mask = surface_mask(route);
    let ground = [p[0], floor, p[2]];
    unsafe {
        bank.emit_with_anchors(route, |i| {
            Anchor::World(if mask & (1 << i) != 0 { ground } else { p }, yaw)
        });
    }
}

fn projected_floor(ctx: &MonsterContext<'_>, p: Point) -> f32 {
    ctx.character()
        .floor_at([p[0], p[1] + 150., p[2]])
        .filter(|f| f.is_finite())
        .unwrap_or_else(|| ctx.ground_height())
}

fn burst_fx(ctx: &MonsterContext<'_>, route: usize, p: Point, yaw: u16) {
    if !ctx.in_active_area() { return; }
    if surface_mask(route) == 0 {
        fx(ctx, route, p, yaw);
    } else {
        burst_layers(effects(ctx), route, p, yaw, projected_floor(ctx, p));
    }
}
include!("registration.rs");
include!("mount.rs");
#[derive(Default)]
struct Brain {
    ride: Ride,
    death: slain::Death,
    engaged_area: Option<u8>,
    opening: bool,
    in_air: bool,
    planner: ol::Planner,
    curve: i32,
    sample: f32,
    motion_fx: motion_fx::Track,
    clip: u16,
    melee: melee::State,
    horn: u8,
    shown: u8,
    break_damage: i32,
    stagger: i32,
    flinch: u16,
    rage: i32,
    hp_mark: u32,
    lost_hp: u32,
    fury: f32,
    retry_rage: f32,
    area: u8,
    orbs: spheres::Field,
    funnel: Option<funnel::Funnel>,
    shield: shield::Shield,
    storm: Option<storm::Cast>,
    sweep: sweep::Sweep,
    lights: cannon::Lights,
    takeoff: Option<takeoff::Shot>,
    takeoff_aim: Option<Point>,
    charge: [(i8, f32); 4],
    status: charge::Status,
    duration: f32,
    react: u16,
    flash_loops: u8,
    elapsed: f32,
    wait: f32,
    idle_cycle: u8,
    air_hits: u8,
    replica: link::BodyLink,
    synced_react: Option<u16>,
    guest_storm: Option<(u16, bool)>,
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
// em049_D1 is the long horn, em049_D2 the smaller dorsal plate.
// Keep the original damaged wing swap. GU may reset draw groups on re-entry.
#[inline(never)]
fn draw(ctx: &mut MonsterContext<'_>, n: u8, wings: bool, angry: bool) {
    let mut wanted: u32 = match n {
        0 => 0b1111011,
        1 => 0b1110101,
        _ => 0b1100101,
    };
    // Groups 1/2 are membranes. Groups 5/6 are the rigid wing cases.
    if !wings { wanted &= !6; }
    let current = unsafe { *((ctx.actor_address() + 272) as *const u32) };
    if angry { wanted <<= 7; }
    for i in 0..14 {
        let bit = 1 << i;
        if (wanted ^ current) & bit != 0 {
            ctx.set_draw_group_visible(i, wanted & bit != 0);
        }
    }
}
fn set_flash_vulnerable(ctx: &MonsterContext<'_>, enable: bool) {
    let status = unsafe { *((ctx.actor_address() + 5160) as *const u32) };
    if status == 0 {
        return;
    }
    unsafe {
        let ptr = (status + 0x3a8) as *mut u32;
        let flags = *ptr;
        let next = if enable { flags | 4 } else { flags & !4 };
        if next != flags {
            *ptr = next;
        }
    }
}
fn airborne_now(ctx: &MonsterContext<'_>, a: ActionId, dead: bool) -> bool {
    if dead || ride_action(a) || !ctx.in_active_area() {
        return false;
    }
    let sample = if ctx.entering_action() {
        0.
    } else {
        ctx.character().motion_sample()
    };
    with_state(ctx, |s| {
        if let Some(c) = s.storm.as_ref() {
            return storm::airborne(c);
        }
        if a.group == 10 {
            return matches!(s.react, 23 | 24);
        }
        if a.group != 3 {
            return false;
        }
        if s.clip == 3 {
            return sample >= 30.;
        }
        if s.in_air {
            return true;
        }
        match s.clip {
            31 => sample >= 90.,
            32 => (30. ..350.).contains(&sample),
            35 | 135 | 137 | 138 => true,
            51 => (20. ..250.).contains(&sample),
            110 => sample < 56.,
            111 => sample >= 34.,
            134 => sample >= 30.,
            136 => sample >= 160.,
            139 => sample < 50.,
            _ => false,
        }
    })
    .unwrap_or(false)
}
unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    draw(ctx, 0, false, false);
    ctx.set_flying(false);
    set_flash_vulnerable(ctx, false);
}
extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    storm::reset();
    if let Some(i) = ctx.roster_slot() {
        drop(ACTORS.with(|a| a.get_mut(i).and_then(Option::take)))
    }
    unsafe {
        // EffectUnique belongs to GU. BankSource borrows it for each batch.
        crate::sound_bank(ctx).preload();
    }
    draw(ctx, 0, false, false)
}
fn red(ctx: &MonsterContext<'_>) -> bool {
    ctx.kind() == port::CAL_SPECIES
}
const RAGE_TIME:f32=150.*60.;
fn enraged(ctx:&MonsterContext<'_>)->bool {
    ctx.is_enraged() || with_state(ctx,|s|s.fury>0.)==Some(true)
}
// Count HP loss independently of the optional damage service. The two
// estimates overlap, so compare their maximum, never their sum.
fn update_rage(ctx:&mut MonsterContext<'_>,dt:f32,enter:bool) {
    let hp=ctx.health().0;
    let native=ctx.is_enraged();
    let start=with_state(ctx,|s|{
        if hp==0 {s.fury=0.;s.hp_mark=0;return false}
        if enter && s.fury<=0. {
            s.fury=RAGE_TIME;
            s.retry_rage=0.;
            s.planner.interrupt(false);
        } else {s.fury=(s.fury-dt).max(0.)}
        if s.fury>0. || native {s.lost_hp=0;s.rage=0;}
        else {s.lost_hp=s.lost_hp.saturating_add(s.hp_mark.saturating_sub(hp));}
        s.hp_mark=hp;
        s.retry_rage-=dt;
        if s.fury>0. && !native && s.retry_rage<=0. {
            s.retry_rage=60.;return true
        }
        false
    });
    if start==Some(true) && ctx.locally_owned() {
        let remaining=with_state(ctx,|s|s.fury).unwrap_or(0.);
        ctx.start_enrage(remaining);
    }
}
extern "C" fn on_damage_queued(ctx: &MonsterContext<'_>, part: u8, amount: i32) {
    if amount <= 0 || !ctx.locally_owned() {
        return;
    }
    let scarlet = red(ctx);
    let angry = enraged(ctx);
    with_state(ctx, |s| {
        if !angry {
            s.rage = s.rage.saturating_add(amount)
        }
        s.stagger = s.stagger.saturating_add(amount);
        if s.stagger >= if scarlet { 1220 } else { 1040 } {
            s.stagger = 0;
            s.flinch = if s.in_air {
                s.air_hits = (s.air_hits+1)%3;
                match s.air_hits {1=>23,2=>24,_=>19}
            } else {
                match part {3|5=>15,4|6=>16,2|7=>14,_=>7}
            }
        }
        if part == 1 && s.horn == 0 {
            s.break_damage = s.break_damage.saturating_add(amount);
            if s.break_damage >= LONG_HORN_DAMAGE {
                s.horn += 1;
                s.break_damage = 0;
                s.flinch = if s.in_air {19}else{14};
            }
        }
    });
}
// GU applies separate part-channel damage at 9D8B4. Channel 2 is impact.
// Wait for the first break to be displayed before crediting a new hit.
#[forge::hook(offset = 0x9d8b4)]
unsafe fn horn_impact(
    actor: u32,
    part: u32,
    channel: u32,
    amount: i32,
    extra: u32,
    flags: u32,
) -> u32 {
    let result = original!(actor, part, channel, amount, extra, flags);
    if part == 1
        && channel == 2
        && amount > 0
        && let Some(ctx) = unsafe { MonsterContext::from_raw(actor) }
        && port::boss(ctx.kind())
        && ctx.locally_owned()
    {
        with_state(&ctx, |s| {
            if s.horn == 1 && s.shown == 1 {
                s.break_damage = s.break_damage.saturating_add(amount);
                if s.break_damage >= 400 {
                    s.horn = 2;
                    s.break_damage = 0;
                    s.flinch = if s.in_air {19}else{14};
                }
            }
        });
    }
    result
}
extern "C" fn hunter_hit(ctx: &MonsterContext<'_>, h: &mut hit::HunterHit<'_>) {
    let pow = h.hit_power();
    if pow == 0 || h.evade_invulnerability_remaining() > 0. {
        return;
    }
    if red(ctx) {
        return;
    }
    charge::apply(ctx,h,pow);
}
include!("actions.rs");
unsafe extern "C" fn choose_action(
    ctx: &mut MonsterContext<'_>,
    requested: ActionId,
    mode: TransitionMode,
) -> ActionDecision {
    if !ctx.locally_owned() || ctx.health().0 == 0 || requested.group != 3 || ctx.emc_table() == 2 {
        return ActionDecision::Native;
    }
    if requested.slot == 128 && (with_state(ctx, |s| s.opening) == Some(true) || storm::request_wait(ctx)) {
        return ActionDecision::Replace {
            action: ActionId::new(3, 129),
            mode,
        };
    }
    if requested.slot != 146 {
        return ActionDecision::Native;
    }
    if storm::request_wait(ctx) {
        return ActionDecision::Replace {action: ActionId::new(3,129),mode};
    }
    let scarlet = red(ctx);
    let rage = enraged(ctx);
    let slot=if let Some((_,diff,distance))=target(ctx) {
        let seed=u32::from(ctx.action_seed()) ^ (ctx.kind().get() as u32).rotate_left(11) ^ distance.to_bits();
        with_state(ctx,|s|{
            if !rage && (s.rage>=1150 || s.lost_hp>=1150) {
                s.planner.interrupt(false);
                return if s.in_air {175} else {134};
            }
            128+s.planner.next(ol::Input {
                scarlet,angry:rage,air:s.in_air,horn:s.horn,distance,diff,difficulty:3,
            },seed)
        }).unwrap_or(147)
    } else {
        with_state(ctx,|s|s.planner.interrupt(true));
        147
    };
    ActionDecision::Replace {
        action: ActionId::new(3, slot),
        mode,
    }
}
fn markers(clip: u16) -> &'static [u32] {
    match clip {
        1 | 56 | 57 | 64..=71 => &[0, 18, 51],
        5 | 6 | 47 => &[0],
        4 => &[0],
        129 => &[0,2,39,62,107,116,126],
        130 => &[0,2,35,52,83],
        134 => &[0,180,198],
        136 => &[0,3,5,15,30,39,66,93,159,165,173,177],
        139 => &[0,59,88],
        30 => &[0, 3],
        31 => &[0, 168, 176,179],
        43 => &[0,110,113,114],
        51 => &[0, 114],
        32 => &[0,180,198],
        33 => &[0,2,6,50,72,78,81,84,87,89,90,119,126,132,140,168],
        34 => &[0,17,30,32,81,95,101,153,155,172,174,264,311,327,348],
        35 => &[0],
        36 => &[0,2,17,21,33,66,68,72,74,75,81,114],
        49 => &[0,2,17,21,36,66,68,75,78,81,105],
        42 => &[0,98,108,110,114,118],
        44 => &[0,96,113,153],
        45 => &[0,96,113,135,153],
        _ => &[0],
    }
}
fn marker(ctx: &mut MonsterContext<'_>, c: u16, t: u32, now: f32) {
    let r = red(ctx);
    let angry = enraged(ctx);
    let p = ctx.character().position();
    let head = ctx.character().joint_position(10).unwrap_or(p);
    if t == 0 {
        melee::begin(ctx,c);
        if c == 30 {
            drop(with_state(ctx, |s| core::mem::take(&mut s.lights.horn)));
        }
        with_state(ctx, |s| {
            s.curve = 0;
            s.sample = 0.;

            s.clip = c;
            s.takeoff_aim = None;
        });
        motion_fx::begin(ctx,c);
        let sound = match c {
            3 => 3,
            4 => 2,
            5 | 6 | 47 => 6,
            26 | 48 | 38 | 86 | 114 | 140 => 5,
            29 | 31 | 43 | 51 => 9,
            32 | 44 | 45 | 134 | 143 => 11,
            34 => 24,
            33 if !r && ctx.current_action().slot==161 => 7,
            42 => 7,
            46 | 55 | 125 | 126 | 132 | 133 => 1,
            35 | 52..=54 => 10,
            _ => return,
        };
        crate::sound_bank(ctx).play_monster(ctx, sound);
        return;
    }
    match c {
        1 | 56 | 57 | 64..=71 => crate::sound_bank(ctx).play_monster(ctx, 4),
        31 | 43 if t==168 || t==110 => takeoff::lock(ctx),
        30 | 31 | 43 | 51 => {
            // Full horn break uses the PartBroken effect with no launch event.
            if with_state(ctx,|s|s.horn>=2)==Some(true) {
                if matches!((c,t),(30,3)|(31,179)|(43,114)|(51,114)) {
                    fx(ctx,17+r as usize,head,ctx.yaw());
                }
                return;
            }
            let aimed=matches!(ctx.current_action().slot,159|171);
            if (c==31 && t!=176) || (c==43 && t!=if aimed {113}else{114}) {return;}
            drop(with_state(ctx,|s|core::mem::take(&mut s.lights.horn)));
            crate::sound_bank(ctx).play_monster(ctx,17);
            if c==31 && !r {takeoff::fire(ctx);}
            else {spheres::fire(ctx,head,c==51,c!=30);}
        }
        44 | 45 if !r => spheres::tail(ctx,c,t),
        32|42|134 if !r => spheres::roulette(ctx,c,t),
        33 if !r && ctx.current_action().slot==161 => {
            if t==78 {spheres::ring(ctx,if angry {6}else{4},false);}
        }
        33|36|49 => sweep::marker(ctx,c,t),
        34 => shield::marker(ctx,t,angry),
        136|139 => funnel::marker(ctx,c,t,now),
        129 => match t {
            126 => spheres::fan(ctx,head),
            2 | 39 => sound_bank(ctx).play_monster(ctx,24),
            62 => sound_bank(ctx).play_monster(ctx,11),
            107 => sound_bank(ctx).play_monster(ctx,5),
            116 => sound_bank(ctx).play_monster(ctx,16),
            _ => {}
        },
        130 if t==52 && r => {
            let (sn,cs)=Angle::from_units(ctx.yaw()).sin_cos();
            let mut q=[p[0]+200.*sn,p[1],p[2]+200.*cs];
            q[1]=projected_floor(ctx,q)+5.;
            fx(ctx,72,q,ctx.yaw());
            sound_bank(ctx).play_monster_at(ctx,0,q);
        }
        130 if matches!(t,2|35|83) => sound_bank(ctx).play_monster(ctx,match t {2=>24,35=>4,_=>25}),
        _ => {}
    }
}
fn motion(ctx: &mut MonsterContext<'_>, list: &[u16], speed: f32, combat: bool) {
    let seg: [MotionSegment; 12] = core::array::from_fn(|i| {
        let clip = list.get(i).copied().unwrap_or(0);
        MotionSegment {
            clip,
            markers: markers(clip),
            transition: MotionSegment::ON_END,
        }
    });
    let sample=if ctx.entering_action() {0.} else {ctx.character().motion_sample()};
    if !ctx.entering_action() { motion_fx::advance(ctx,sample); if combat {melee::advance(ctx,sample);} }
    let blue_lift = !red(ctx) && matches!(ctx.current_action().slot,159|252);
    if !ctx.entering_action() && sample.is_finite() {
        let f = sample.max(0.) * 0.5;
        if let Some((c, d)) = with_state(ctx, |s| {
            if !list.contains(&s.clip) || sample <= s.sample { return (0,0); }
            s.sample=sample;
            let a = yaw::YAW[s.clip as usize];
            let j = (f as usize).min(a.len() - 1);
            let now =
                a[j] + ((a[(j + 1).min(a.len() - 1)] - a[j]) as f32 * (f - libm::floorf(f))) as i32;
            let limit=(scene_frames().clamp(0.,3.)*1500.) as i32;
            let d = (now - s.curve).clamp(-limit,limit);
            s.curve += d;
            (s.clip, d)
        }) {
            if d != 0 {
                ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(d as u16)))
            }
            if ctx.locally_owned() && combat && !matches!(ctx.current_action().slot,251|252)
                && (match c {
                    29 => true,
                    31 if blue_lift => (133.0..168.).contains(&sample),
                    31 => f < 72.,
                    43 | 51 => f < 44.,
                    129 => (6.0..48.).contains(&f) || f >= 63.,
                    130 => f < 23.,
                    26 | 38 | 48 | 50 | 52 | 53 | 55 | 86 | 114 | 124 | 140 => f < 20.,
                    _ => false,
                })
            {
                if let Some((y, _, _)) = target(ctx) {
                    let turn = if c == 31 && blue_lift {
                        (if enraged(ctx) {270.} else {200.}) * (65536./360./60.)
                    } else if matches!(c,129|130) {950.} else {440.};
                    steer(ctx, y, turn)
                }
            }
        }
    }
    let mut done=false;
    ctx.tick_motion_sequence_with(
        0,
        &seg[..list.len()],
        |_, clip| if matches!(clip,27|28|30|39..=41|87|88|116|123|125|127|137..=139|141|142) {2.} else {8.},
        marker,
        |ctx| {
            done=true;
            if list == [34] {shield::close(ctx);}
            if matches!(list.last(),Some(33|36|49)) {sweep::close(ctx);}
            if combat {
                with_state(ctx,|s|{
                    if matches!(s.clip,3|31|135) {s.in_air=true;}
                    if matches!(s.clip,4|28|50|55|110|123|128|145) {s.in_air=false;}
                    s.planner.complete(ctx.current_action().slot.saturating_sub(128),s.in_air);
                });
                ctx.close_attacks();
                ctx.resume_emc_at_state(1)
            } else {
                ctx.resume_emc()
            }
        },
    );
    if done { melee::reset(ctx); motion_fx::close(ctx); return; }
    ctx.set_motion_speed(speed*with_state(ctx,|s|match (s.clip,ctx.current_action().slot,red(ctx)) {(27,237,_)=>1.,(27,_,true)=>1.2,_=>segment_speed(s.clip)}).unwrap_or(1.));
    if matches!(list.last(),Some(33|36|49)) {
        sweep::follow(ctx,scene_frames().clamp(0.,3.),sample);
    }
}
fn reaction(ctx: &mut MonsterContext<'_>, a: ActionId, dt: f32) {
    ctx.close_attacks();
    let timed = matches!(a.slot,29..=32|69|96..=102);
    let entry = ctx.entering_action();
    let duration = ctx.ailment_frames();
    let owned = ctx.locally_owned();
    let Some((c, age, saved)) = with_state(ctx, |s| {
        if entry || s.react == 0 {
            s.flash_loops = if a.slot == 83 { 3 } else { 0 };
            let synced = (!owned).then(|| s.synced_react.take()).flatten();
            s.react = if let Some(clip) = synced {
                clip
            } else {
                match a.slot {
                    29 => 11,
                    30 => 12,
                    31 => 62,
                    96..=102 => 9,
                    32 => 14,
                    69 => 13,
                    83 => 19,
                    167 => 25,
                    _ if s.in_air && matches!(s.flinch,23|24) => s.flinch,
                    _ if s.in_air => 19,
                    _ => s.flinch.max(7),
                }
            };
            s.elapsed = 0.;
            s.duration = duration;
            s.in_air = matches!(s.react,23|24);
            s.planner.interrupt(!s.in_air);
            s.flinch = 0;
        }
        s.elapsed += dt;
        (s.react, s.elapsed, s.duration)
    }) else {
        return;
    };
    if entry {motion_fx::begin(ctx,c)} else {motion_fx::advance(ctx,ctx.character().motion_sample());}
    let end = !entry
        && age > 4.
        && (ctx.character().motion_ended() || age > yaw::YAW[c as usize].len() as f32 * 2. + 15.);
    let expired = duration <= 0. && (a.slot < 96 || ctx.trap_frames() <= 0.);
    if entry {
        crate::sound_bank(ctx).play_monster(
            ctx,
            match c {
                11 => 19,
                19 | 25 => 20,
                _ => 13,
            },
        );
        let seg = [MotionSegment {
            clip: c,
            markers: &[],
            transition: MotionSegment::ON_END,
        }];
        ctx.tick_motion_sequence_with(0, &seg, |_, _| 4., |_, _, _, _| {}, |_| {});
    } else if a.slot == 29 && end || a.slot == 30 && expired {
        if ctx.locally_owned() {
            if a.slot == 29 {
                ctx.set_ailment_frames(saved)
            }
            ctx.request_action(
                ActionId::new(10, if a.slot == 29 { 30 } else { 69 }),
                TransitionMode::Interrupt,
            );
        }
    } else if end || timed && expired && matches!(c,9|62|14|17) {
        let next = match c {
            19 => 20,
            20 => 21,
            21 => {
                if with_state(ctx, |s| {
                    if s.flash_loops > 0 {
                        s.flash_loops -= 1;
                        true
                    } else {
                        false
                    }
                }) == Some(true)
                {
                    21
                } else {
                    22
                }
            }
            25 => 22,
            62 | 9 if expired => 10,
            62 => 9,
            14|15|16 if timed && expired => 18,
            14..=16 => 17,
            17 if timed && !expired => 17,
            17 => 18,
            9 | 12 => c,
            _ => 0,
        };
        if next == 0 {
            if ctx.locally_owned() {
                if timed && a.slot < 96 {
                    ctx.finish_timed_ailment()
                }
                ctx.resume_emc_at_state(1)
            }
        } else {
            with_state(ctx, |s| {
                s.react = next;
                s.elapsed = 0.;
            });
            if next != c {
                motion_fx::begin(ctx, next);
            }
            ctx.play_clip_blended(next, 0, 3.);
        }
    }
    ctx.set_motion_speed(1.);
}
// 9D458 grants GU break rewards and replicates the credit. A3C94 only
// controls persistent geometry. Keep bit zero reserved for tail sever.
#[inline(never)]
fn award_horn(ctx: &mut MonsterContext<'_>, level: u8) -> u8 {
    let actor = ctx.actor_address();
    let status = unsafe { *((actor + 5160) as *const u32) };
    if status == 0 {
        return 0;
    }
    let flags = || unsafe { *((status + 0x5cbe) as *const u8) };
    if ctx.locally_owned() && level > 0 {
        let award: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(forge::mem::text_addr() + 0x9d458) };
        for id in 1..=level.min(2) {
            if flags() & (1 << id) == 0 {
                unsafe { award(actor, u32::from(id), 0) }
                ctx.mark_broken_parts(1 << (id + 7));
            }
        }
    }
    if flags() & 4 != 0 {
        2
    } else if flags() & 2 != 0 {
        1
    } else {
        0
    }
}
unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, a: ActionId) {
    let dead = a.group == 11 || ctx.health().0 == 0;
    let dt = scene_frames().clamp(0., 3.);
    tick_inner(ctx, a, dead);
    let airborne = airborne_now(ctx, a, dead);
    ctx.set_flying(airborne);
    set_flash_vulnerable(ctx, airborne);
    if !dead {
        link::send_body(ctx, a, dt);
    }
}
fn tick_inner(ctx: &mut MonsterContext<'_>, a: ActionId, dead: bool) {
    let dt = scene_frames().clamp(0., 3.);
    if !ride_action(a) || dead {
        clear_ride(ctx)
    }
    let area = ctx.character().area();
    let entered = ctx.entering_action();
    update_rage(ctx,dt,entered && a.group==3 && matches!(a.slot,134|175));
    let credit = award_horn(ctx, with_state(ctx, |s| s.horn).unwrap_or(0));
    let Some((change, n, level, flinch, sweeping, in_storm)) = with_state(ctx, |s| {
        s.horn = s.horn.max(credit);
        let changed = s.area != area;
        if changed || dead {
            s.area = area;
            s.charge = [(0, 0.); 4];
            s.planner.interrupt(true);
            s.flinch = 0;
            s.air_hits = 0;
            s.in_air = false;
            s.replica.release_guest();
            s.synced_react = None;
            s.guest_storm = None;
        }
        if a.group != 10 {
            s.react = 0
        }
        let n = if s.horn != s.shown {
            s.shown = s.horn;
            s.horn
        } else {
            0
        };
        (changed, n, s.horn, s.flinch, s.sweep.clip!=0, s.storm.is_some())
    }) else {
        return;
    };
    if entered || change || dead || a.group!=3 || !ctx.in_active_area() {melee::reset(ctx);}
    // Storm drives its own motion clock, leaving GU's sequence phase at zero.
    if (entered && !in_storm) || change || (dead && a.group!=11) { motion_fx::close(ctx); }
    if !red(ctx) {shield::tick(ctx,a,dt,entered || dead || change);}
    if sweeping && (entered || dead || change || a.group!=3 || !ctx.in_active_area()) {
        sweep::close(ctx);
    }
    if !red(ctx) {charge::update(ctx,dt,dead || change);}
    cannon::tick(ctx, a, dt, dead || change);
    takeoff::step(ctx,dt,dead || change);
    spheres::step(
        ctx,
        dt,
        dead || change || a.group != 3 || !ctx.in_active_area(),
    );
    if red(ctx) {funnel::tick(ctx,a,dt,entered || dead || change);}
    let wings = if dead || change || ride_action(a) || !matches!(a.group,3|10) {
        false
    } else {
        let sample=if entered {0.}else{ctx.character().motion_sample()};
        let waiting=a.group==3 && matches!(a.slot,128|129|146|147);
        let hover=waiting && target(ctx).is_some();
        with_state(ctx,|s|{
            let clip=if a.group==10 {
                if entered && a.slot==83 {19} else if entered && matches!(s.flinch,23|24|19) {s.flinch} else if entered {0} else {s.react}
            } else if waiting {
                if s.in_air && hover {2} else if !hover && ((entered && s.in_air) || (!entered && s.clip==4)) {4} else {0}
            } else if entered {entry_clip(u16::from(a.slot.saturating_sub(128)),red(ctx))} else {s.clip};
            yaw::WINGS.get(clip as usize).is_some_and(|&(lo,hi)|
                lo!=u16::MAX && sample>=lo as f32 && sample<=hi as f32)
        }).unwrap_or(false)
    };
    draw(ctx, level,wings,!dead && enraged(ctx));
    if n != 0 {
        fx(ctx,
            46,
            ctx.character()
                .joint_position(25)
                .unwrap_or(ctx.character().position()),
            ctx.yaw(),
        );
        crate::sound_bank(ctx).play_monster(ctx, 13);
    }
    if storm::advance_pair(ctx,a,dt,level,dead,change,flinch>0) {return;}
    if dead {
        if a.group == 11 {
            slain::tick(ctx, a.slot)
        }
        return;
    }
    if ride_action(a) {
        tick_ride(ctx, a, dt, 0);
        return;
    }
    if a.group == 10 {
        reaction(ctx, a, dt);
        return;
    }
    if flinch > 0
        && a.group == 3
        && ctx.locally_owned()
        && ctx.request_action(ActionId::new(10, 7), TransitionMode::Interrupt)
    {
        return;
    }
    let travelling = ctx.emc_table() == 2
        || matches!(a.group, 1 | 2)
        || (a.group == 3 && matches!(a.slot, 240..=242));
    if travelling {
        if entered {
            ctx.close_attacks();
        }
        if ctx.locally_owned()
            && let Some(aim) = ctx.target_yaw()
        {
            steer(ctx, aim, 1200.);
        }
        let spd = match a.slot {
            240 => 0.86,
            242 => 0.72,
            _ => 1.12,
        };
        motion(ctx, &[1], spd, false);
        return;
    }
    if a.group != 3 {
        motion(ctx, &[0], 1., false);
        return;
    }
    refresh_engagement(ctx);
    if matches!(a.slot, 128 | 129 | 146 | 147) {
        if target(ctx).is_none() {
            let rest=with_state(ctx,|s|{
                if entered {
                    s.idle_cycle=s.idle_cycle.wrapping_add(1);
                    s.clip=if s.in_air {4} else {match s.idle_cycle%5 {2=>63,4=>106,_=>0}};
                }
                s.in_air=false;s.planner.interrupt(true);s.clip
            }).unwrap_or(0);
            if entered {motion_fx::begin(ctx,rest);melee::begin(ctx,rest);} else {
                let sample=ctx.character().motion_sample();
                motion_fx::advance(ctx,sample);melee::advance(ctx,sample);
            }
            ctx.tick_motion_sequence_with(
                0,
                &[MotionSegment {
                    clip: rest,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                }],
                |_, _| 4.,
                |_, _, _, _| {},
                |ctx| {
                    motion_fx::begin(ctx, rest);
                    melee::begin(ctx, rest);
                    if ctx.locally_owned() {
                        ctx.resume_emc();
                    } else {
                        ctx.restart_motion_sequence();
                    }
                },
            );
            return;
        }
        if a.slot == 128 {
            with_state(ctx, |s| s.opening = true);
            motion(ctx, &[5], 1., false);
            return;
        }
        // Do not pre-rotate here. The OL tree tests the target sector and
        // explicitly requests turns. Preserve its cursor through GU's wait.
        let delay = if with_state(ctx,|s|s.planner.active())==Some(true) {1.}
                    else if enraged(ctx) {18.} else {32.};
        if with_state(ctx, |s| {
            if entered {
                s.wait = 0.
            }
            s.wait += dt;
            s.wait >= delay
        }) == Some(true)
        {
            ctx.resume_emc();
            return;
        }
        let idle = if with_state(ctx, |s| s.in_air) == Some(true) {
            2
        } else {
            0
        };
        motion(ctx, &[idle], 1., false);
        return;
    }
    let c = a.slot.saturating_sub(128) as u16;
    if a.slot<128 || (c>=97 && action_path(c,red(ctx)).is_empty()) {
        ctx.resume_emc();
        return;
    }
    if entered {
        ctx.close_attacks();
        with_state(ctx, |s| {
            if c == 3 {
                s.in_air = true;
            }
        });
    }
    // Guests do not run the owner's EMC completion callback.
    if !entered {
        let sample=ctx.character().motion_sample();
        with_state(ctx, |s| {
            if matches!(s.clip,31|134) && sample>=152. {s.in_air=true;}
            if matches!(s.clip,4|50|123|128|145|28|110) && sample>=match s.clip {
                4=>36., 50=>135., 123|128=>48., 110=>92., _=>2.
            } {s.in_air=false;}
        });
    }
    let one = [c];
    let path=action_path(c,red(ctx));
    let speed=if enraged(ctx) && !matches!(c,6|47|34|116) {1.25}else{1.};
    motion(ctx,if path.is_empty(){&one}else{path},speed,true)
}
static READY: AtomicBool = AtomicBool::new(false);
extern "C" fn bind() {
    if READY.swap(true, Ordering::AcqRel) {
        return;
    }
    if !archive::bind(archive::Route {
        namespace: c"em149_fx",
        archive: cr"arc\mhol\em149_fx",
        dependency: None,
    }) {
        forge::log::prelude::error!("em149 fx unavailable");
    }
    if let Err(e) = mhfz_sdk::monster::register_port(&DEFINITION) {
        forge::log::prelude::error!("em149 register {e:?}");
        return;
    }
    forge::install_hook!(forge::mem::text_addr(), horn_impact);
    link::install_pose_sync();
    progress::install();
    battle_music::install();
    gear::install();
    contact::install();
}
#[forge::entry]
fn start() {
    mhgu_sdk::monster::when_ready(bind);
}
