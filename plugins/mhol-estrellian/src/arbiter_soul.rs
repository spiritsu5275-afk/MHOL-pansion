use crate::butterflies::OwnedEffect;
use mhgu_sdk::{
    archive,
    combat::collision::hurt::{HurtScene, Monster, MonsterSpawn, VolumeAnchor},
    particle::{Anchor, Bank},
};

type Point = [f32; 3];
static SOUL_FX: Bank = Bank::new(
    cr"effect\arb_soul\swarm",
    &[
        0, 0, 1, 0, 1, 0, 1, 0, 2, 0, 1, 0, 3, 0, 2, 0, 5, 0, 19, 0, 24, 0, 1, 0,
    ],
);
static SHOW: Shared<[[Option<OwnedEffect>; 4]; 3]> =
    Shared::new([const { [const { None }; 4] }; 3]);
fn bind_soul() {
    if !archive::bind(archive::Route {
        namespace: c"arb_soul",
        archive: cr"arc\mhol\arb_soul",
        dependency: None,
    }) {
        forge::log::prelude::error!("arbiter set: soul archive route unavailable");
    }
}
fn clear_fx() {
    SHOW.with(|all| {
        for wings in all {
            for fx in wings {
                *fx = None;
            }
        }
    });
}
fn wing(i: usize, p: Point, yaw: u16, phase: f32) {
    if get::<u32>(forge::mem::text_addr() + 0x188a0d4) == 0 {
        return;
    }
    let flap = (libm::sinf(phase) * 8300. + 3200.) as i16;
    let pitch = (libm::cosf(phase * 0.25) * 1700.) as i16;
    SHOW.with(|all| {
        for (j, fx) in all[i].iter_mut().enumerate() {
            let roll = match j {
                1 => flap,
                2 => -flap,
                _ => 0,
            };
            let angles = [pitch as u16, yaw, roll as u16];
            if !fx.as_ref().is_some_and(|f| f.pose(p, angles)) {
                *fx = Some(OwnedEffect::emit_from(&SOUL_FX, j, Anchor::World(p, yaw)));
            }
        }
    });
}
fn dist(a: Point, b: Point) -> f32 {
    libm::sqrtf((0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f32>())
}
fn heading(x: f32, z: f32) -> u16 {
    (libm::atan2f(x, z) * 10430.378) as i32 as u16
}
fn set<T>(a: u32, value: T) {
    unsafe { (a as *mut T).write_unaligned(value) }
}
fn impact(h: u32, m: &Monster<'_>, pos: Point, heal: i16, part: u8) {
    let max = m.max_health();
    if max == 0 {
        return;
    }
    let amount = (max / 50).clamp(1, i16::MAX as u32) as u16;
    m.queue_part_hit(part, amount);
    let hp = get::<i16>(h + 5078);
    let cap = get::<i16>(h + 5080);
    if heal > 0 && hp > 0 && cap > hp {
        let new = hp.saturating_add(heal).min(cap);
        set(h + 5078, new);
        set(h + 5082, get::<i16>(h + 5082).max(new).min(cap));
    }
    unsafe {
        SOUL_FX.emit(4, Anchor::World(pos, 0));
    }
}
#[derive(Clone, Copy)]
struct Flight {
    victim: MonsterSpawn,
    pos: Point,
    life: f32,
    part: u8,
    heal: i16,
    offset: Point,
    anchor: Option<VolumeAnchor>,
}
#[derive(Clone, Copy)]
struct Soul {
    count: usize,
    heal: i16,
    time: f32,
    down: bool,
    armed: bool,
    previous: i16,
    flights: [Option<Flight>; 3],
    reserved: Option<i16>,
    sp: bool,
}
impl Soul {
    const EMPTY: Self = Self {
        count: 0,
        heal: 0,
        time: 0.,
        down: false,
        armed: false,
        previous: 0,
        flights: [None; 3],
        reserved: None,
        sp: false,
    };
    fn boosted(raw: i16) -> i16 {
        (i32::from(raw) * 11 / 10).min(1600) as i16
    }
    // GU E6890 copies displayed attack (calc+826) into the current battle
    // value (calc+796). Consume both immediately, even on a multi-hit frame.
    fn panel(&self, h: u32, on: bool) {
        let eq = equip(h);
        if eq == 0 || self.previous <= 0 {
            return;
        }
        let calc = eq + 4;
        let high = Self::boosted(self.previous);
        let (old, new) = if on {
            (self.previous, high)
        } else {
            (high, self.previous)
        };
        for off in [796, 826] {
            if get::<i16>(calc + off) == old {
                set(calc + off, new);
                if off == 826 {
                    let base = get::<i16>(calc + 332);
                    set(
                        calc + 944,
                        if new > base {
                            1u32
                        } else if new < base {
                            2
                        } else {
                            0
                        },
                    );
                }
            }
        }
        set(h + 0x13cc, get::<u32>(h + 0x13cc) | 1);
    }
    fn grant(&mut self, band: usize) {
        self.count = 3;
        self.heal = [20, 30, 50, 70, 100][band];
        self.flights = [None; 3];
        // An unused charge survives a refresh. Do not charge the same reservation twice.
    }
    fn orbit(&self, i: usize, p: Point) -> Point {
        let a = self.time * 0.043 + i as f32 * 2.094395;
        let radius = 82. + libm::sinf(1.6 * a + self.time * 0.012) * 13.;
        [
            p[0] + libm::sinf(a) * radius,
            p[1] + 105. + 34. * libm::sinf(2. * a + self.time * 0.009),
            p[2] + libm::cosf(a) * radius,
        ]
    }
    fn pay(&self, h: u32, t: Target) -> i16 {
        let mut paid = false;
        for i in 0..3 {
            if i == t.slot || !art_is_equipped(h, i) || get::<i16>(h + 0x275e + i * 2) <= 0 {
                continue;
            }
            let slot = h + 0x2758 + i * 2;
            let cur = get::<u16>(slot);
            if cur > 0 {
                set(slot, cur - cur.div_ceil(5));
                paid = true;
            }
        }
        if paid { self.heal } else { 0 }
    }
    fn launch(&mut self, h: u32, m: &Monster<'_>, heal: i16, hit: Option<(u32, u32)>) {
        if self.count == 0 {
            return;
        }
        self.count -= 1;
        let origin = m.character().position();
        let mut offset = [0., 65., 0.];
        let mut part = 0;
        let mut anchor = None;
        if let Some((data, row)) = hit {
            if row != 0 {
                let index = get::<u8>(row + 8);
                if index < 8 {
                    part = index;
                }
            }
            let point = get::<Point>(data + 32);
            if dist(origin, point) < 4000. {
                offset = core::array::from_fn(|j| point[j] - origin[j]);
            }
            if get::<u32>(data + 172) != 0 {
                anchor = unsafe { VolumeAnchor::from_hit(h, data, m.character().actor_address()) }
                    .map(|v| v.0);
            }
        }
        self.flights[self.count] = Some(Flight {
            victim: m.spawn(),
            pos: self.orbit(self.count, get(h + 64)),
            life: 180.,
            part,
            offset,
            heal,
            anchor,
        });
    }
    fn hit(&mut self, c: &TraitCritContext) {
        let Some(heal) = self.reserved.take() else {
            return;
        };
        let Some(scene) = (unsafe { HurtScene::from_raw(c.player) }) else {
            return;
        };
        if let Some(m) = scene
            .monsters()
            .find(|m| m.character().actor_address() == c.monster)
        {
            self.launch(c.player, &m, heal, Some((c.hit_data, c.part_data)));
        } else {
            // A small monster can use the physical buff but is not a living roster target.
            self.reserved = Some(heal);
        }
    }
    fn tick(&mut self, h: u32, dt: f32, t: Option<Target>) {
        let sp = get::<f32>(h + 0x2b14) > 0.;
        if sp != self.sp {
            self.sp = sp;
            set(h + 0x13cc, get::<u32>(h + 0x13cc) | 1);
        }
        let chord = get::<u32>(h + 5116) & 0x0c000000 == 0x0c000000;
        let press = chord && !self.down;
        self.down = chord;
        if self.count == 0 && self.flights.iter().all(Option::is_none) {
            return;
        }
        let old = self.time;
        self.time += dt;
        let p = get::<Point>(h + 64);
        let Some(scene) = (unsafe { HurtScene::from_raw(h) }) else {
            return;
        };
        if press
            && self.count > 0
            && let Some(t) = t
        {
            if !self.armed && self.reserved.is_none() {
                self.reserved = Some(self.pay(h, t));
                self.armed = true;
                self.previous = get::<i16>(equip(h) + 830);
                self.panel(h, true);
            } else if let Some(m) = scene.monsters().min_by(|a, b| {
                dist(a.character().position(), p).total_cmp(&dist(b.character().position(), p))
            }) {
                let heal = match self.reserved.take() {
                    Some(x) => x,
                    None => self.pay(h, t),
                };
                self.launch(h, &m, heal, None);
            }
        }
        for i in 0..self.count {
            let pos = self.orbit(i, p);
            wing(
                i,
                pos,
                heading(pos[2] - p[2], p[0] - pos[0]),
                self.time * 0.62 + i as f32 * 1.8,
            );
            if ((old + i as f32 * 5.) / 16.) as u32 != ((self.time + i as f32 * 5.) / 16.) as u32 {
                trail(
                    pos,
                    [pos[0] + pos[2] - p[2], pos[1], pos[2] + p[0] - pos[0]],
                );
            }
        }
        for i in self.count..3 {
            let Some(mut shot) = self.flights[i].take() else {
                continue;
            };
            if let Some(m) = scene.find_spawn(shot.victim) {
                let origin = m.character().position();
                let goal = shot
                    .anchor
                    .as_ref()
                    .and_then(|a| unsafe { a.position_for(h) })
                    .unwrap_or_else(|| core::array::from_fn(|j| origin[j] + shot.offset[j]));
                let d = dist(goal, shot.pos);
                let age = 180. - shot.life;
                let stride = dt * (10. + (age * 1.7).min(30.));
                if d <= 12. + stride {
                    impact(h, &m, goal, shot.heal, shot.part);
                } else if d.is_finite() && shot.life > dt {
                    let before = shot.pos;
                    let yaw = heading(goal[0] - before[0], goal[2] - before[2]);
                    for (x, y) in shot.pos.iter_mut().zip(goal) {
                        *x += (y - *x) * stride / d;
                    }
                    shot.life -= dt;
                    wing(i, shot.pos, yaw, self.time * 0.85);
                    if age == 0. || (age / 3.) as u32 != ((age + dt) / 3.) as u32 {
                        trail(before, goal);
                    }
                    self.flights[i] = Some(shot);
                }
            }
            if self.flights[i].is_none() {
                SHOW.with(|all| all[i] = [const { None }; 4]);
            }
        }
    }
}
fn trail(start: Point, goal: Point) {
    if get::<u32>(forge::mem::text_addr() + 0x188a0d4) == 0 {
        return;
    }
    let yaw = heading(start[0] - goal[0], start[2] - goal[2]);
    unsafe {
        let x = start[0] - goal[0];
        let z = start[2] - goal[2];
        let pitch = heading(goal[1] - start[1], libm::sqrtf(x * x + z * z));
        SOUL_FX.emit(5, Anchor::RotatedWorld(start, [pitch, yaw, 0]));
    }
}
