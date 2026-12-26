//! Arbiter Estrellian (em113_02) world-space Dragon Energy Orbs (TripleShoot) and
//! Homing Hunter-Art Energy Siphon visual orbs.

use crate::{butterflies::OwnedEffect, port_u02};
use mhgu_sdk::{
    combat::collision::scene_frames,
    geometry::{Angle, Bearing, world_offset},
    monster::context::MonsterContext,
    particle::Anchor,
};

const MAX_ORBS: usize = 6;
const MAX_SIPHONS: usize = 6;

const HDE_DRAGON_ORB: u16 = 8;
const HDE_DRAGON_ORB_BLAST: u16 = 9;

struct Echo {
    pos: [f32; 3],
    age: f32,
    yaw: u16,
}
struct DragonOrb {
    empowered: bool,
    pos: [f32; 3],
    hit: u32,
    vel: [f32; 3],
    yaw: u16,
    age: f32,
    effect: OwnedEffect,
}

struct SiphonOrb {
    pos: [f32; 3],
    age: f32,
    effect: OwnedEffect,
}

#[derive(Default)]
pub struct ArbiterOrbs {
    orbs: [Option<DragonOrb>; MAX_ORBS],
    siphons: [Option<SiphonOrb>; MAX_SIPHONS],
    volley_yaw: Option<u16>,
    empowered: bool,
    echoes: [Option<Echo>; 3],
}

fn emit_world(route: usize, pos: [f32; 3], yaw: u16) {
    unsafe {
        let _ = port_u02::EFFECTS.emit(route, Anchor::World(pos, yaw));
    }
}

// One finite set per projectile. A released unit is never moved or stopped again.
fn follow(
    effect: &mut OwnedEffect,
    visible: bool,
    core: usize,
    trail: usize,
    pos: [f32; 3],
    yaw: u16,
    age: f32,
    dt: f32,
) {
    if !visible {
        *effect = OwnedEffect::default();
        return;
    }
    if effect.active() {
        effect.move_to(pos, yaw);
    } else {
        *effect = OwnedEffect::emit_from(&port_u02::EFFECTS, core, Anchor::World(pos, yaw));
    }
    // Only non-relative smoke and fire remain behind. This also works without an observer.
    if age <= dt || (age / 8.) as u32 != ((age - dt) / 8.) as u32 {
        emit_world(trail, pos, yaw);
    }
}

impl ArbiterOrbs {
    #[inline(never)]
    pub fn empower(&mut self, active: bool) {
        self.empowered = active;
    }
    pub fn pending(&self) -> bool {
        self.echoes.iter().any(Option::is_some) || self.orbs.iter().flatten().any(|o| o.empowered)
    }
    pub fn disarm(&mut self) {
        self.empowered = false;
        self.echoes = [const { None }; 3];
        for o in self.orbs.iter_mut().flatten() {
            o.empowered = false;
        }
    }
    #[inline(never)]
    pub fn spawn_triple_orb(&mut self, origin: [f32; 3], yaw: u16, marker: u32) {
        // em013launch_firemode.xml, EnergyBall1..3, projectile 1125.
        // HD02 supplies only the origin (boneLocalAngle=0). Freeze the body
        // axis on shot 1, including when a new volley interrupts an old one.
        let [x, forward, up] = match marker {
            108 => {
                self.volley_yaw = Some(yaw);
                [8., 15., -1.3]
            }
            141 => [0., 15., -1.5],
            189 => [-6., 15., -0.8],
            _ => return,
        };
        let axis = *self.volley_yaw.get_or_insert(yaw);
        if marker == 189 {
            self.volley_yaw = None;
        }
        // OL metres/second (X,Y,Z) -> GU centimetres/scene frame (-X,Z,Y).
        const RATE: f32 = 100. / 60.;
        let vel = world_offset(
            [0.; 3],
            Angle::from_units(axis),
            [-x * RATE, up * RATE, forward * RATE],
        );
        let aim = Bearing::between_xz((0., 0.), (vel[0], vel[2])).yaw;
        for slot in &mut self.orbs {
            if slot.is_none() {
                *slot = Some(DragonOrb {
                    empowered: self.empowered,
                    pos: origin,
                    hit: 0,
                    vel,
                    yaw: aim.units(),
                    age: 0.0,
                    effect: OwnedEffect::default(),
                });
                break;
            }
        }
    }

    pub fn spawn_siphon_orb(&mut self, from_hunter_pos: [f32; 3]) {
        let p = [from_hunter_pos[0], from_hunter_pos[1] + 95.0, from_hunter_pos[2]];
        for slot in &mut self.siphons {
            if slot.is_none() {
                *slot = Some(SiphonOrb {
                    pos: p,
                    age: 0.0,
                    effect: OwnedEffect::default(),
                });
                break;
            }
        }
    }

    pub fn clear(&mut self, ctx: &MonsterContext<'_>) {
        for orb in self.orbs.iter_mut().flatten() {
            if orb.hit != 0 {
                ctx.cancel_world_attack(orb.hit);
            }
        }
        self.orbs = [const { None }; MAX_ORBS];
        self.volley_yaw = None;
        self.disarm();
        self.siphons = [const { None }; MAX_SIPHONS];
    }

    pub fn tick(&mut self, ctx: &mut MonsterContext<'_>) {
        let dt = scene_frames().clamp(0.0, 3.0);
        if dt <= 0.0 {
            return;
        }
        let visible = ctx.in_active_area();
        let boss_pos = ctx.character().position();
        let boss_chest = [boss_pos[0], boss_pos[1] + 195.0, boss_pos[2]];
        let hunters = ctx.hunters_in_area();

        if !visible || ctx.current_action().slot == 157 {
            self.disarm();
        }
        for echo in &mut self.echoes {
            let Some(e) = echo else {
                continue;
            };
            let elapsed = e.age;
            e.age += dt;
            // Pulse every 24 frames at the actual 0.65 * 360 cm contact radius.
            if elapsed == 0. || (elapsed / 24.) as u32 != (e.age / 24.) as u32 && e.age < 72. {
                unsafe {
                    port_u02::EFFECTS.emit(
                        port_u02::FX_NOVA_RIM,
                        Anchor::ScaledWorld {
                            position: e.pos,
                            angles: [0, e.yaw, 0],
                            scale: 0.234,
                        },
                    );
                }
            }
            if e.age >= 72. {
                let _ = ctx.world_attack_at(HDE_DRAGON_ORB_BLAST, e.pos, 0.65, 0., 0.);
                unsafe {
                    port_u02::EFFECTS.emit(
                        port_u02::FX_DRAGON_ORB_BLAST,
                        Anchor::ScaledWorld {
                            position: e.pos,
                            angles: [0, e.yaw, 0],
                            scale: 0.65,
                        },
                    );
                }
                port_u02::SOUND.play_monster_at(ctx, port_u02::SE_BOOM, e.pos);
                *echo = None;
            }
        }
        // 1. Flight, then impact at the projectile's own position (HTS row 9).
        for slot in &mut self.orbs {
            let Some(orb) = slot.as_mut() else { continue };
            if !visible {
                if orb.hit != 0 {
                    ctx.cancel_world_attack(orb.hit);
                }
                *slot = None;
                continue;
            }
            orb.age += dt;
            let next = [
                orb.pos[0] + orb.vel[0] * dt,
                orb.pos[1] + orb.vel[1] * dt,
                orb.pos[2] + orb.vel[2] * dt,
            ];
            let hit_wall = ctx.terrain_blocks_path(orb.pos, next) == Some(true);
            let floor_y = ctx.character().floor_at(next).unwrap_or(boss_pos[1]);
            let hit_floor = next[1] <= floor_y + 24.0;
            let hit_hunter = hunters.iter().flatten().any(|h| {
                libm::hypotf(h[0] - next[0], h[2] - next[2]) < 155.0
                    && libm::fabsf((h[1] + 90.0) - next[1]) < 155.0
            });
            orb.pos = next;
            if orb.age >= 95.0 || hit_wall || hit_floor || hit_hunter {
                if orb.hit != 0 {
                    ctx.cancel_world_attack(orb.hit);
                }
                let blast_pos = [orb.pos[0], floor_y.max(orb.pos[1] - 20.0), orb.pos[2]];
                let _ = ctx.world_attack_at(HDE_DRAGON_ORB_BLAST, blast_pos, 1.0, 0.0, 0.0);
                if orb.empowered
                    && let Some(slot) = self.echoes.iter_mut().find(|s| s.is_none())
                {
                    *slot = Some(Echo {
                        pos: [orb.pos[0], floor_y + 8., orb.pos[2]],
                        age: 0.,
                        yaw: orb.yaw,
                    });
                }
                if visible {
                    emit_world(port_u02::FX_DRAGON_ORB_BLAST, blast_pos, orb.yaw);
                }
                port_u02::SOUND.play_monster_at(ctx, port_u02::SE_BOOM, blast_pos);
                *slot = None;
                continue;
            }
            // One retained contact per bolt, including fractional scene ticks.
            if orb.hit != 0 {
                let id = orb.hit;
                if !ctx.sustain_world_attack_swept(id, orb.pos) {
                    ctx.sustain_world_attack(id, orb.pos);
                }
            } else {
                orb.hit = ctx
                    .spawn_world_attack(&mhgu_sdk::monster::world::WorldAttack {
                        row: HDE_DRAGON_ORB,
                        yaw: orb.yaw,
                        position: orb.pos,
                        scale: 1.,
                        delay: 0.,
                        elapsed: 0.,
                        damage_flags: 0,
                    })
                    .unwrap_or(0);
            }
            follow(
                &mut orb.effect,
                visible,
                port_u02::FX_BOLT_CORE,
                port_u02::FX_BOLT_TRAIL,
                orb.pos,
                orb.yaw,
                orb.age,
                dt,
            );
        }

        // 2. Update Homing Hunter-Art Siphon Orbs flying back into Arbiter Estrellian's chest!
        for slot in &mut self.siphons {
            let Some(s) = slot.as_mut() else { continue };
            s.age += dt;
            let dx = boss_chest[0] - s.pos[0];
            let dy = boss_chest[1] - s.pos[1];
            let dz = boss_chest[2] - s.pos[2];
            let dist = libm::sqrtf(dx * dx + dy * dy + dz * dz);
            if dist < 120.0 || s.age >= 70.0 {
                if visible {
                    let chest = ctx
                        .character()
                        .joint_position(port_u02::JOINT_WING as u16)
                        .unwrap_or(boss_chest);
                    emit_world(port_u02::FX_SIPHON_END, chest, ctx.yaw());
                    if let Some(parent) = ctx.character().particle_parent() {
                        unsafe {
                            port_u02::EFFECTS.emit(
                                port_u02::FX_SIPHON_GAIN,
                                Anchor::Joint {
                                    parent,
                                    joint: port_u02::JOINT_WING,
                                    offset: None,
                                },
                            );
                        }
                    }
                }
                *slot = None;
                continue;
            }
            let step = (28.0 * dt).min(dist);
            s.pos[0] += dx / dist * step;
            s.pos[1] += dy / dist * step;
            s.pos[2] += dz / dist * step;
            follow(
                &mut s.effect,
                visible,
                port_u02::FX_DRAIN_CORE,
                port_u02::FX_DRAIN_TRAIL,
                s.pos,
                0,
                s.age,
                dt,
            );
        }
    }
}
