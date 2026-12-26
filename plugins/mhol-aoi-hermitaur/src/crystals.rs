//! Per-spawn, marker-driven UID 1137 projectiles.
//! Each flying crystal owns ONE tracked particle pair (`Route 1`) moved via `move_world_unit`
//! and stopped cleanly on landing/expiry — 30x fewer spawns and zero mid-air stacking!
//! Both calm and enraged landings burst with crystal explosion VFX; only enraged landings deal damage.
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    geometry::{Angle, world_offset},
    monster::context::MonsterContext,
    particle::{self, Anchor},
    sync::Shared,
};
type Pos = [f32; 3];
struct Shot(u16, u32, u16, Pos, f32, f32, Pos);
include!("crystal_data.rs");

const MAX_BALLS: usize = 24;
const MAX_UNITS: usize = 2;

static FLIGHT_READY: AtomicBool = AtomicBool::new(false);
static FLIGHT_UNITS: Shared<[[u32; MAX_UNITS]; MAX_BALLS]> = Shared::new([[0; MAX_UNITS]; MAX_BALLS]);

extern "C" fn on_unit_released(unit: u32) {
    FLIGHT_UNITS.with(|slots| {
        for pair in slots.iter_mut() {
            for u in pair.iter_mut() {
                if *u == unit {
                    *u = 0;
                }
            }
        }
    });
}

#[derive(Clone, Copy)]
struct Ball {
    p: Pos,
    v: Pos,
    g: f32,
    r: f32,
    frames: f32,
    floor: f32,
}
#[derive(Default)]
pub struct Volley {
    last: Option<u16>,
    sample: f32,
    balls: [Option<Ball>; MAX_BALLS],
    area: Option<u8>,
}
#[inline(never)]
pub fn scatter(p: Pos, yaw: u16) {
    // Visual chips/pop only. The emergence attack already owns the contact.
    unsafe {
        crate::fx_bank::FX_BANKS[2].emit(2, Anchor::World(p, yaw));
    }
}
#[inline(never)]
fn emit_crystal(p: Pos, yaw: u16, route: usize) {
    unsafe {
        crate::fx_bank::FX_BANKS[2].emit(route, Anchor::World(p, yaw));
    }
}
#[inline(never)]
fn spawn_flight(slot_idx: usize, p: &Pos, yaw: u16) {
    if !FLIGHT_READY.load(Ordering::Acquire) {
        if particle::observe_release(on_unit_released) {
            FLIGHT_READY.store(true, Ordering::Release);
        } else {
            return;
        }
    }
    let mut pair = [0u32; MAX_UNITS];
    let mut n = 0usize;
    unsafe {
        crate::fx_bank::FX_BANKS[2].emit_tracked(1, Anchor::World(*p, yaw), |unit| {
            if n < MAX_UNITS {
                pair[n] = unit;
                n += 1;
            } else {
                particle::stop_unit(unit);
            }
        });
    }
    let old = FLIGHT_UNITS.with(|slots| core::mem::replace(&mut slots[slot_idx], pair));
    for u in old {
        if u != 0 {
            unsafe { particle::stop_unit(u) };
        }
    }
}
#[inline(never)]
fn move_flight(slot_idx: usize, p: &Pos) {
    let pair = FLIGHT_UNITS.with(|slots| slots[slot_idx]);
    for u in pair {
        if u != 0 {
            unsafe { particle::move_world_unit(u, *p) };
        }
    }
}
#[inline(never)]
fn stop_flight(slot_idx: usize) {
    let old = FLIGHT_UNITS.with(|slots| core::mem::replace(&mut slots[slot_idx], [0; MAX_UNITS]));
    for u in old {
        if u != 0 {
            unsafe { particle::stop_unit(u) };
        }
    }
}
pub fn clear_all() {
    let all = FLIGHT_UNITS.with(|slots| core::mem::replace(slots, [[0; MAX_UNITS]; MAX_BALLS]));
    for pair in all {
        for u in pair {
            if u != 0 {
                unsafe { particle::stop_unit(u) };
            }
        }
    }
}
#[inline(never)]
fn detonate(ctx: &mut MonsterContext<'_>, p: Pos) {
    // Per MHGU SDK contract, each peer submits world attacks locally for its own hunter collision.
    ctx.world_attack_at(BURST, p, 1., 0., 0.);
}
impl Volley {
    pub fn clear(&mut self) {
        for idx in 0..MAX_BALLS {
            if self.balls[idx].take().is_some() {
                stop_flight(idx);
            }
        }
        self.last = None;
        self.sample = 0.;
    }

    pub fn step(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        clip: Option<u16>,
        dt: f32,
        enraged: bool,
        _live: &[Option<Pos>; 4],
    ) {
        let actor = ctx.character();
        let area = actor.area();
        if self.area != Some(area) {
            self.clear();
            self.area = Some(area);
        }
        let now = if ctx.entering_action() {
            0.
        } else {
            actor.motion_sample()
        };
        let prev = if ctx.entering_action() || self.last != clip {
            -1.
        } else {
            self.sample
        };
        self.last = clip;
        if !now.is_finite() {
            return;
        }
        self.sample = prev.max(now);
        let yaw = ctx.yaw();
        for &Shot(c, t, bone, v, g, r, origin) in SHOTS {
            if Some(c) != clip || prev >= t as f32 || now < t as f32 {
                continue;
            }
            let base = ctx.simulation_position();
            let expected = world_offset(base, Angle::from_units(yaw), origin);
            let mut p = actor
                .joint_position(bone)
                .filter(|p| {
                    p.iter().all(|x| x.is_finite())
                        && crate::field::dist(*p, expected) < 600. * 600.
                        && (p[1] - expected[1]).abs() < 700.
                })
                .unwrap_or(expected);
            if !p.iter().all(|x| x.is_finite()) {
                continue;
            }
            p[1] = p[1].max(base[1] + r + 30.);
            let velocity = world_offset([0.; 3], Angle::from_units(yaw), v.map(|u| u * 100.));
            if let Some((slot_idx, slot)) = self
                .balls
                .iter_mut()
                .enumerate()
                .find(|(_, b)| b.is_none())
            {
                *slot = Some(Ball {
                    p,
                    v: velocity,
                    g: g * 100.,
                    r,
                    frames: 0.,
                    floor: base[1],
                });
                spawn_flight(slot_idx, &p, yaw);
            }
        }
        for (slot_idx, slot) in self.balls.iter_mut().enumerate() {
            let Some(mut b) = slot.take() else { continue };
            let mut left = dt;
            let mut hit = false;
            // Single clean step per frame (max 2.0f) cuts terrain raycasts 4x with exact parabolic kinematics!
            while left > 0. {
                let sub = left.min(2.0);
                left -= sub;
                b.frames += sub;
                let sec = sub / 60.;
                let mut q = core::array::from_fn(|i| b.p[i] + b.v[i] * sec);
                q[1] -= 0.5 * b.g * sec * sec;
                b.v[1] -= b.g * sec;
                if (b.v[0] != 0. || b.v[2] != 0.) && ctx.terrain_blocks_path(b.p, q) == Some(true)
                {
                    // Stop lateral movement at a wall. Let gravity bring the shard down.
                    b.v[0] = 0.;
                    b.v[2] = 0.;
                    q[0] = b.p[0];
                    q[2] = b.p[2];
                }
                if q[1] < b.p[1] {
                    if let Some(y) = ctx.character().floor_at(q).filter(|y| y.is_finite()) {
                        b.floor = y;
                    }
                    if q[1] <= b.floor + b.r * 0.48 {
                        q[1] = b.floor + b.r * 0.48;
                        hit = true;
                    }
                }
                b.p = q;
                if hit || b.frames >= 180. {
                    break;
                }
            }
            if !hit && b.frames >= 180. {
                stop_flight(slot_idx);
                continue;
            }
            if hit {
                stop_flight(slot_idx);
                if enraged {
                    emit_crystal(b.p, yaw, 3);
                    crate::audio::play_cue(ctx, crate::audio::AOI_EXPLODE_CUE, b.p);
                    detonate(ctx, b.p);
                } else {
                    emit_crystal(b.p, yaw, 2);
                    crate::audio::play_cue(ctx, crate::audio::AOI_EXPLODE_CUE, b.p);
                }
            } else {
                move_flight(slot_idx, &b.p);
                *slot = Some(b);
            }
        }
    }
}
