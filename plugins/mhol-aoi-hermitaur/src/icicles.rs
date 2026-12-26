//! Ceiling icicle-harvest projectiles for Knight & Swordmaster Ceanataur (Frozen Seaway Area 6).
//! Drops real 3D stalactite model-particles directly from the ceiling slashes (NO ground warning rings!)
//! and detonates on floor contact with 3D ice-shatter VFX + SDK WorldAttack.
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    monster::context::MonsterContext,
    particle::{self, Anchor},
    sync::Shared,
};

include!("icicle_data.rs");

type Pos = [f32; 3];
const MAX_ICICLES: usize = 12;
const MAX_UNITS: usize = 2;

const CEIL_SLASH_ROUTE: [usize; 2] = [6, 5];
const ICICLE_FALL_ROUTE: [usize; 2] = [7, 6];
const ICICLE_SHATTER_ROUTE: [usize; 2] = [8, 7];

static ICICLE_READY: AtomicBool = AtomicBool::new(false);
static ICICLE_UNITS: Shared<[[u32; MAX_UNITS]; MAX_ICICLES]> =
    Shared::new([[0; MAX_UNITS]; MAX_ICICLES]);

extern "C" fn on_icicle_released(unit: u32) {
    ICICLE_UNITS.with(|slots| {
        for pair in slots.iter_mut() {
            for u in pair.iter_mut() {
                if *u == unit {
                    *u = 0;
                }
            }
        }
    });
}

pub fn clear_all() {
    let all = ICICLE_UNITS.with(|slots| core::mem::replace(slots, [[0; MAX_UNITS]; MAX_ICICLES]));
    for pair in all {
        for u in pair {
            if u != 0 {
                unsafe { particle::stop_unit(u) };
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Icicle {
    kind: usize,
    p: Pos,
    vy: f32,
    delay: f32,
    spawned: bool,
    frames: f32,
    floor: f32,
    yaw: u16,
}

#[derive(Default)]
pub struct IcicleRain {
    last_clip: Option<u16>,
    sample: f32,
    seed: u32,
    area: Option<u8>,
    items: [Option<Icicle>; MAX_ICICLES],
}

#[inline(never)]
fn emit_ceil_fx(k: usize, route: usize, p: Pos, yaw: u16) {
    if option_env!("EM151_REVIEW").is_none() {
        unsafe {
            crate::fx_bank::FX_BANKS[k].emit(route, Anchor::World(p, yaw));
        }
    }
}

#[inline(never)]
fn spawn_icicle_unit(slot_idx: usize, k: usize, p: &Pos, yaw: u16) {
    if option_env!("EM151_REVIEW").is_some() {
        return;
    }
    if !ICICLE_READY.load(Ordering::Acquire) {
        if particle::observe_release(on_icicle_released) {
            ICICLE_READY.store(true, Ordering::Release);
        } else {
            return;
        }
    }
    let mut pair = [0u32; MAX_UNITS];
    let mut n = 0usize;
    unsafe {
        crate::fx_bank::FX_BANKS[k].emit_tracked(
            ICICLE_FALL_ROUTE[k],
            Anchor::World(*p, yaw),
            |unit| {
                if n < MAX_UNITS {
                    pair[n] = unit;
                    n += 1;
                } else {
                    particle::stop_unit(unit);
                }
            },
        );
    }
    let old = ICICLE_UNITS.with(|slots| core::mem::replace(&mut slots[slot_idx], pair));
    for u in old {
        if u != 0 {
            unsafe { particle::stop_unit(u) };
        }
    }
}

#[inline(never)]
fn move_icicle_unit(slot_idx: usize, p: &Pos) {
    let pair = ICICLE_UNITS.with(|slots| slots[slot_idx]);
    for u in pair {
        if u != 0 {
            unsafe { particle::move_world_unit(u, *p) };
        }
    }
}

#[inline(never)]
fn stop_icicle_unit(slot_idx: usize) {
    let old = ICICLE_UNITS.with(|slots| core::mem::replace(&mut slots[slot_idx], [0; MAX_UNITS]));
    for u in old {
        if u != 0 {
            unsafe { particle::stop_unit(u) };
        }
    }
}

#[inline(never)]
fn impact_icicle(ctx: &mut MonsterContext<'_>, k: usize, p: Pos) {
    // Per MHGU SDK contract, each peer submits world attacks locally for its own hunter collision.
    ctx.world_attack_at(ICICLE_BURST[k], p, 1., 0., 0.);
}

impl IcicleRain {
    fn next_rand(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let bits = (self.seed >> 16) as f32 / 32768.0;
        bits - 1.0 // [-1.0, +1.0)
    }

    pub fn clear(&mut self) {
        for idx in 0..MAX_ICICLES {
            if self.items[idx].take().is_some() {
                stop_icicle_unit(idx);
            }
        }
        self.last_clip = None;
        self.sample = 0.;
    }

    fn queue(&mut self, k: usize, x: f32, y_top: f32, z: f32, floor_y: f32, delay: f32, yaw: u16) {
        if let Some((slot_idx, slot)) = self
            .items
            .iter_mut()
            .enumerate()
            .find(|(_, item)| item.is_none())
        {
            let p = [x, y_top, z];
            *slot = Some(Icicle {
                kind: k,
                p,
                vy: -130.0,
                delay,
                spawned: delay <= 0.0,
                frames: 0.0,
                floor: floor_y,
                yaw,
            });
            if delay <= 0.0 {
                spawn_icicle_unit(slot_idx, k, &p, yaw);
            }
        }
    }

    pub fn step(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        k: usize,
        clip: Option<u16>,
        dt: f32,
        roof: Option<(Pos, Pos)>,
        live: &[Option<Pos>; 4],
    ) {
        if k >= 2 || option_env!("EM151_REVIEW").is_some() {
            return;
        }
        let area = ctx.character().area();
        if self.area != Some(area) {
            self.clear();
            self.area = Some(area);
        }
        let entering = ctx.entering_action();
        if entering || self.seed == 0 {
            let synced_seed = u32::from(ctx.action_seed());
            self.seed = synced_seed
                .wrapping_mul(0x9e3779b9)
                ^ ((k as u32 + 1).wrapping_mul(2654435761))
                ^ 0x517cc1b7;
            if self.seed == 0 {
                self.seed = 0x517cc1b7;
            }
        }

        let now = if ctx.entering_action() {
            0.0
        } else {
            ctx.character().motion_sample()
        };
        let prev = if ctx.entering_action() || self.last_clip != clip || now + 1.0 < self.sample {
            -1.0
        } else {
            self.sample
        };
        self.last_clip = clip;
        if now.is_finite() {
            self.sample = prev.max(now);
        }

        // Ceiling harvest slashes: Attack_TopDragonDashLoop / End
        // 武镰蟹 (k=0): loop=89, end=90 ; 剑豪镰蟹 (k=1): loop=90, end=91
        let loop_clip = 89 + k as u16;
        let end_clip = 90 + k as u16;
        if let (Some((floor_ref, anchor)), Some(c)) = (roof, clip) {
            let markers: &[f32] = if c == loop_clip {
                &[12.0, 46.0, 80.0]
            } else if c == end_clip {
                &[16.0, 54.0, 96.0]
            } else {
                &[]
            };
            let yaw = ctx.yaw();
            for &m in markers {
                if prev < m && now >= m {
                    // Emit ceiling-aligned ice-shear slash right at ceiling height above the claws
                    let claw = ctx
                        .character()
                        .joint_position(25)
                        .or_else(|| ctx.character().joint_position(20))
                        .filter(|p| p.iter().all(|x| x.is_finite()))
                        .unwrap_or(anchor);
                    let slash_pos = [
                        anchor[0] + (claw[0] - anchor[0]).clamp(-260.0, 260.0),
                        anchor[1] - 45.0,
                        anchor[2] + (claw[2] - anchor[2]).clamp(-260.0, 260.0),
                    ];
                    emit_ceil_fx(k, CEIL_SLASH_ROUTE[k], slash_pos, yaw);

                    // Drop 3 staggered 3D icicles from the ceiling (NO ground warning rings!)
                    let y_top = anchor[1] - 75.0;
                    // 1st icicle: aimed near live hunter XZ (with dodgeable natural scatter), clamped under roof
                    if let Some(hunter) = live.iter().flatten().next().copied() {
                        let dx = (hunter[0] - anchor[0]).clamp(-1350.0, 1350.0);
                        let dz = (hunter[2] - anchor[2]).clamp(-1350.0, 1350.0);
                        let sx = self.next_rand() * 165.0;
                        let sz = self.next_rand() * 165.0;
                        let tx = anchor[0] + dx + sx;
                        let tz = anchor[2] + dz + sz;
                        let fy = ctx
                            .character()
                            .floor_at([tx, floor_ref[1] + 200.0, tz])
                            .filter(|y| y.is_finite())
                            .unwrap_or(floor_ref[1]);
                        self.queue(k, tx, y_top, tz, fy, 0.0, yaw);
                    }
                    // 2nd & 3rd icicles: scatter along the ceiling harvest swath
                    for step_idx in 0..2 {
                        let ox = self.next_rand() * 520.0;
                        let oz = self.next_rand() * 520.0;
                        let tx = anchor[0] + ox;
                        let tz = anchor[2] + oz;
                        let fy = ctx
                            .character()
                            .floor_at([tx, floor_ref[1] + 200.0, tz])
                            .filter(|y| y.is_finite())
                            .unwrap_or(floor_ref[1]);
                        self.queue(k, tx, y_top, tz, fy, 6.0 * (step_idx + 1) as f32, yaw);
                    }
                }
            }
        }

        // Advance active falling icicles with gravity
        for (slot_idx, slot) in self.items.iter_mut().enumerate() {
            let Some(mut ic) = slot.take() else { continue };
            if ic.delay > 0.0 {
                ic.delay -= dt;
                if ic.delay <= 0.0 && !ic.spawned {
                    ic.spawned = true;
                    spawn_icicle_unit(slot_idx, ic.kind, &ic.p, ic.yaw);
                }
                *slot = Some(ic);
                continue;
            }
            let sec = dt / 60.0;
            ic.frames += dt;
            let g = 1850.0;
            ic.p[1] += ic.vy * sec - 0.5 * g * sec * sec;
            ic.vy -= g * sec;

            if let Some(y) = ctx.character().floor_at(ic.p).filter(|y| y.is_finite()) {
                ic.floor = y;
            }
            let hit = ic.p[1] <= ic.floor + 35.0;
            if hit {
                ic.p[1] = ic.floor + 28.0;
                stop_icicle_unit(slot_idx);
                emit_ceil_fx(ic.kind, ICICLE_SHATTER_ROUTE[ic.kind], ic.p, ic.yaw);
                impact_icicle(ctx, ic.kind, ic.p);
            } else if ic.frames >= 180.0 {
                stop_icicle_unit(slot_idx);
            } else {
                move_icicle_unit(slot_idx, &ic.p);
                *slot = Some(ic);
            }
        }
    }
}
