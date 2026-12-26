//! Estrellian's Starlight Butterfly (星羽蝶) moving projectiles and tracked particle units.
use crate::port;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    geometry::Bearing,
    monster::{context::MonsterContext, world::WorldAttack},
    particle::{self, Anchor},
    sync::Shared,
};

pub(crate) const FX_BUTTERFLY_ORB: usize = 0;

pub(crate) const HDE_BUTTERFLY_ORB: u16 = 8;

struct SlotPool {
    slots: Vec<Vec<u32>>,
    free: Vec<u16>,
    by_unit: Vec<(u32, u16)>,
}

impl SlotPool {
    const fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            by_unit: Vec::new(),
        }
    }

    fn insert(&mut self, units: &[u32]) -> u16 {
        if units.is_empty() {
            return 0;
        }
        let slot_idx = if let Some(idx) = self.free.pop() {
            usize::from(idx)
        } else {
            let Ok(idx) = u16::try_from(self.slots.len()) else {
                return 0;
            };
            if idx == u16::MAX {
                return 0;
            }
            self.slots.push(Vec::new());
            usize::from(idx)
        };
        let slot_u16 = slot_idx as u16;
        let slot = &mut self.slots[slot_idx];
        slot.clear();
        slot.extend_from_slice(units);
        for &unit in units {
            match self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
                Ok(idx) => {
                    let prev = self.by_unit[idx].1;
                    if prev != slot_u16 {
                        self.slots[usize::from(prev)].retain(|&u| u != unit);
                    }
                    self.by_unit[idx].1 = slot_u16;
                }
                Err(idx) => self.by_unit.insert(idx, (unit, slot_u16)),
            }
        }
        slot_u16 + 1
    }

    fn remove_unit(&mut self, unit: u32) {
        if let Ok(idx) = self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
            let (_, slot_idx) = self.by_unit.remove(idx);
            let slot = &mut self.slots[usize::from(slot_idx)];
            if let Some(pos) = slot.iter().position(|&u| u == unit) {
                slot.swap_remove(pos);
            }
        }
    }

    fn drain_slot(&mut self, id: u16, out: &mut Vec<u32>) {
        let Some(slot_u16) = id.checked_sub(1) else {
            return;
        };
        let Some(slot) = self.slots.get_mut(usize::from(slot_u16)) else {
            return;
        };
        for &unit in slot.iter() {
            out.push(unit);
            if let Ok(idx) = self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
                self.by_unit.remove(idx);
            }
        }
        slot.clear();
        self.free.push(slot_u16);
    }
}

static POOL: Shared<SlotPool> = Shared::new(SlotPool::new());

extern "C" fn released(unit: u32) {
    POOL.with(|pool| pool.remove_unit(unit));
}

#[derive(Default)]
pub struct OwnedEffect(u16);

impl OwnedEffect {
    pub fn emit(route: usize, anchor: Anchor) -> Self {
        Self::emit_from(port::effects(), route, anchor)
    }

    pub fn emit_from(bank: &'static particle::Bank, route: usize, anchor: Anchor) -> Self {
        static OBSERVER_READY: AtomicBool = AtomicBool::new(false);
        if !OBSERVER_READY.load(Ordering::Acquire) {
            if !particle::observe_release(released) {
                return Self(0);
            }
            OBSERVER_READY.store(true, Ordering::Release);
        }
        let mut units = Vec::new();
        unsafe {
            bank.emit_tracked(route, anchor, |unit| {
                units.push(unit);
            });
        }
        let id = POOL.with(|pool| pool.insert(&units));
        if id == 0 && !units.is_empty() {
            for &unit in &units {
                unsafe { particle::stop_unit(unit) };
            }
            return Self(0);
        }
        Self(id)
    }

    pub fn move_to(&self, position: [f32; 3], heading: u16) -> bool {
        self.pose(position, [0, heading, 0])
    }

    pub fn active(&self) -> bool {
        self.0 != 0
    }

    pub fn pose(&self, position: [f32; 3], angles: [u16; 3]) -> bool {
        let Some(slot_u16) = self.0.checked_sub(1) else {
            return false;
        };
        // The hunter's three butterflies move 12 one/two-layer effects per
        // update. Snapshot small handles on the stack, unlock before GU calls.
        let mut small = [0u32; 2];
        let mut large = Vec::new();
        let n = POOL.with(|pool| {
            let Some(slot) = pool.slots.get(usize::from(slot_u16)) else { return 0 };
            if slot.len() <= small.len() {
                small[..slot.len()].copy_from_slice(slot);
            } else {
                large.extend_from_slice(slot);
            }
            slot.len()
        });
        let units = if n <= small.len() { &small[..n] } else { large.as_slice() };
        for &unit in units {
            unsafe { particle::pose_world_unit(unit, position, angles) };
        }
        !units.is_empty()
    }
}

impl Drop for OwnedEffect {
    fn drop(&mut self) {
        if self.0 == 0 {
            return;
        }
        let mut units = Vec::new();
        POOL.with(|pool| pool.drain_slot(self.0, &mut units));
        for unit in units {
            unsafe { particle::stop_unit(unit) };
        }
    }
}

type Pos = [f32; 3];

fn mix(a: Pos, b: Pos, t: f32) -> Pos {
    core::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}

pub(crate) fn fly_fx(route: usize, position: Pos, yaw: u16) {
    unsafe {
        port::effects().emit(route, Anchor::World(position, yaw));
    }
}

pub fn count(stage: u8) -> usize {
    [4, 7, 10][usize::from(stage.min(2))]
}

fn anchor(ctx: &MonsterContext<'_>, i: usize) -> Option<Pos> {
    ctx.character()
        .joint_position(port::FLYERS[i])
        .filter(|p| p.iter().all(|v| v.is_finite()))
}

fn target(ctx: &MonsterContext<'_>) -> Option<Pos> {
    let [x, y, z] = ctx.primary_target_position()?;
    let p = ctx.simulation_position();
    let d = Bearing::between_xz((p[0], p[2]), (x, z)).distance;
    (d <= 2700. && y.is_finite()).then_some([x, y + 70., z])
}

struct Dive {
    index: usize,
    age: f32,
    start: Pos,
    position: Pos,
    aim: Pos,
    heading: u16,
    approach: f32,
    effect: OwnedEffect,
    contact: Option<u32>,
    attempted: bool,
}

impl Dive {
    fn cancel(&mut self, ctx: &mut MonsterContext<'_>) {
        if let Some(id) = self.contact.take() {
            ctx.cancel_world_attack(id);
        }
    }

    fn advance(&mut self, ctx: &mut MonsterContext<'_>, delta: f32) -> bool {
        let before = self.age;
        self.age += delta;
        if self.age < 0. {
            return true;
        }
        if before < 0. {
            let (Some(pos), Some(aim)) = (anchor(ctx, self.index), target(ctx)) else {
                return false;
            };
            self.start = pos;
            self.position = pos;
            self.aim = aim;
            let bearing = Bearing::between_xz((pos[0], pos[2]), (aim[0], aim[2]));
            self.heading = bearing.yaw.units();
            // Approach at up to ~15 m/s before the final close-range slash.
            self.approach = ((bearing.distance - 285.) / 25.)
                .max((pos[1] + 72. - aim[1] - 145.).abs() / 24.)
                .clamp(10., 96.);
            self.effect = OwnedEffect::emit(
                FX_BUTTERFLY_ORB,
                Anchor::ScaledWorld {
                    position: pos,
                    angles: [0, self.heading, 0],
                    scale: 1.48,
                },
            );
            if self.effect.0 == 0 {
                report_missing_orb();
                return false;
            }
            fly_fx(port::FX_LIFT, pos, self.heading);
        }
        // M028 startup lasts .347s. Lock aim before the strike so a roll can evade it.
        let windup = 21.;
        let t = self.age - windup - self.approach;
        let old = t - delta;
        if t < 0.
            && let Some(p) = target(ctx)
        {
            // A target change must never teleport the moving butterfly.
            let change = Bearing::between_xz((self.aim[0], self.aim[2]), (p[0], p[2]));
            let gap = change.distance.max((self.aim[1] - p[1]).abs()).max(1.);
            self.aim = mix(self.aim, p, delta * 0.15f32.min(8. / gap));
        }
        let [x, y, z] = self.aim;
        let bearing = Bearing::between_xz((self.start[0], self.start[2]), (x, z));
        let (sx, sz) = bearing.yaw.sin_cos();
        let run = bearing.distance.min(285.);
        let near = [x - sx * run, y + 145., z - sz * run];
        let far = [x + sx * 225., y + 64., z + sz * 225.];
        let raised = [self.start[0], self.start[1] + 72., self.start[2]];
        let home = anchor(ctx, self.index).unwrap_or(self.start);
        let pos = if self.age < windup {
            mix(self.start, raised, self.age / windup)
        } else if t < 0. {
            mix(raised, near, (self.age - windup) / self.approach.max(1.))
        } else if t < 13. {
            mix(near, self.aim, t / 13.)
        } else if t < 24. {
            mix(self.aim, far, (t - 13.) / 11.)
        } else {
            let u = ((t - 24.) / (38. + self.approach * 0.5)).min(1.);
            let mut p = mix(far, home, u);
            p[1] += u * (1. - u) * 600.;
            p
        };
        if t >= 24. + 38. + self.approach * 0.5 {
            return false;
        }
        let yaw = Bearing::between_xz((self.position[0], self.position[2]), (pos[0], pos[2]));
        if yaw.distance > 0.1 {
            self.heading = yaw.yaw.units();
        }
        self.position = pos;
        if !pos.iter().all(|v| v.is_finite()) {
            return false;
        }
        if !self.effect.move_to(pos, self.heading) {
            report_missing_orb();
            return false;
        }
        if t >= 0. && old < 0. {
            fly_fx(port::FX_DIVE, pos, self.heading);
        }
        if self.age >= windup && t < 0. && (self.age / 10.) as u32 != (before / 10.) as u32 {
            fly_fx(port::FX_WAKE, pos, self.heading);
        }
        if t >= 24. && old < 24. {
            fly_fx(port::FX_RETURN, pos, self.heading);
        }
        // Full swept slash contact window across the dive pass!
        if (2.0..22.0).contains(&t) {
            if !self.attempted {
                self.attempted = true;
                self.contact = ctx.spawn_world_attack(&WorldAttack {
                    row: HDE_BUTTERFLY_ORB,
                    yaw: self.heading,
                    position: pos,
                    scale: 1.,
                    delay: 0.,
                    elapsed: 0.,
                    damage_flags: 0,
                });
                if self.contact.is_none() && ctx.locally_owned() {
                    static WARNED: AtomicBool = AtomicBool::new(false);
                    if !WARNED.swap(true, Ordering::Relaxed) {
                        forge::log::prelude::error!("estrellian M028 contact rejected");
                    }
                }
            }
            if let Some(id) = self.contact {
                if !ctx.sustain_world_attack_swept(id, pos) {
                    ctx.sustain_world_attack(id, pos);
                }
            }
        } else {
            self.cancel(ctx);
        }
        true
    }
}

#[derive(Default)]
pub struct Swarm {
    shots: Vec<Dive>,
    cooldown: f32,
    next: usize,
}

#[allow(dead_code)]
impl Swarm {
    pub fn away(&self) -> u16 {
        self.shots
            .iter()
            .filter(|d| d.effect.0 != 0)
            .fold(0, |mask, d| mask | (1 << d.index))
    }
    pub fn clear(&mut self, ctx: &mut MonsterContext<'_>) {
        for mut shot in self.shots.drain(..) {
            shot.cancel(ctx);
        }
        self.cooldown = 0.;
    }
    pub fn order(&mut self, ctx: &MonsterContext<'_>, stage: u8, n: usize) {
        if !ctx.in_active_area() || target(ctx).is_none() {
            return;
        }
        let size = count(stage);
        let mut queued = 0;
        for _ in 0..size {
            let index = self.next % size;
            self.next = (index + 1) % size;
            if self.shots.iter().any(|d| d.index == index) {
                continue;
            }
            self.shots.push(Dive {
                index,
                age: -1. - queued as f32 * 12.,
                start: [0.; 3],
                position: [0.; 3],
                aim: [0.; 3],
                heading: 0,
                approach: 0.,
                effect: OwnedEffect::default(),
                contact: None,
                attempted: false,
            });
            queued += 1;
            if queued == n {
                break;
            }
        }
        self.cooldown = [285., 245., 210.][usize::from(stage.min(2))];
    }
    pub fn update(&mut self, ctx: &mut MonsterContext<'_>, stage: u8, combat: bool) {
        if !ctx.in_active_area() {
            self.clear(ctx);
            return;
        }
        let delta = mhgu_sdk::combat::collision::scene_frames().min(4.);
        if delta <= 0. {
            return;
        }
        if combat && target(ctx).is_some() {
            self.cooldown -= delta;
            if self.cooldown <= 0. && self.shots.is_empty() {
                self.order(ctx, stage, 1 + usize::from(stage));
            }
        }
        self.shots.retain_mut(|shot| {
            if shot.advance(ctx, delta) {
                true
            } else {
                shot.cancel(ctx);
                false
            }
        });
    }
}

fn report_missing_orb() {
    static REPORTED: AtomicBool = AtomicBool::new(false);
    if !REPORTED.swap(true, Ordering::Relaxed) {
        forge::log::prelude::error!("estrellian orb rejected, PEL={}", unsafe {
            port::effects().resource()
        });
    }
}
