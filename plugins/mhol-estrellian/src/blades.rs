//! Crystal feathers (em013 flyobj 286). Markers and launch angles come from the OL bank.
//!
//! Item 11:
//! - Every feather waits 2.0s (120 frames @60Hz) after landing.
//! - Each feather-spawning move randomly designates ONE feather to hatch into a Starlight Butterfly
//!   (using real MHOL `m028_start.caf` animation) IF AND ONLY IF live butterflies < MAX_BUTTERFLIES (5).
//! - All other feathers (and ALL feathers when live butterflies == 5) explode with blow-away AoE
//!   damage (`HDE_FEATHER_BLAST`, row 14) and vanish cleanly!
use crate::{butterflies::OwnedEffect, port};
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::Angle,
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
};

const HDE_FEATHER_BLAST: u16 = 14;
const LANDED_FUSE_FRAMES: f32 = 120.0; // Exact 2.0s @60Hz

pub struct Blades {
    shots: Vec<Blade>,
    rng: u32,
    volley_slot: u8,
    volley_chosen: usize,
    volley_emitted: usize,
}

impl Default for Blades {
    fn default() -> Self {
        Self {
            shots: Vec::new(),
            rng: 0xB1AD_E113,
            volley_slot: 0,
            volley_chosen: 0,
            volley_emitted: 0,
        }
    }
}

struct Blade {
    position: [f32; 3],
    velocity: [f32; 3],
    angles: [u16; 3],
    age: f32,
    landed: Option<f32>,
    will_hatch: bool,
    body: OwnedEffect,
    contact: Option<u32>,
}

fn units(degrees: i32) -> u16 {
    (degrees * 65536 / 360) as u16
}

impl Blades {
    fn next_rand(&mut self, salt: u32) -> u32 {
        self.rng = self
            .rng
            .wrapping_mul(1664525)
            .wrapping_add(1013904223)
            .wrapping_add(salt);
        self.rng
    }

    /// Start a fresh feather volley for combat action `slot` and randomly select 1 feather to hatch.
    pub fn begin_volley(&mut self, slot: u8, salt: u32) {
        let count = port::BLADES
            .iter()
            .filter(|b| b[0] == i32::from(slot))
            .count();
        self.volley_slot = slot;
        self.volley_emitted = 0;
        self.volley_chosen = if count > 0 {
            ((self.next_rand(salt ^ u32::from(slot)) >> 8) as usize) % count
        } else {
            0
        };
    }

    pub fn launch(&mut self, ctx: &mut MonsterContext<'_>, slot: u8, frame: u32) {
        if !ctx.in_active_area() {
            return;
        }
        // Auto-initialize volley if not yet primed for this action cast
        if self.volley_slot != slot {
            self.begin_volley(slot, frame ^ u32::from(ctx.yaw()));
        }
        for [action, stamp, tail, height, pitch, yaw] in port::BLADES {
            if action != i32::from(slot) || stamp != frame as i32 || self.shots.len() >= 16 {
                continue;
            }
            let ordinal = self.volley_emitted;
            self.volley_emitted += 1;
            let will_hatch = ordinal == self.volley_chosen;

            let mut position = if tail != 0 {
                if ctx.tail_detached() {
                    continue;
                }
                let Some(p) = ctx.character().joint_position(port::JOINT_TAIL as u16) else {
                    continue;
                };
                p
            } else if slot == 139 {
                // MH_ROOT vertical travel is baked into BD00 in this LMT.
                let Some(p) = ctx.character().joint_position(0) else {
                    continue;
                };
                p
            } else {
                ctx.character().position()
            };
            if !position.iter().all(|v| v.is_finite()) {
                continue;
            }
            position[1] += height as f32;
            let heading = ctx.yaw().wrapping_add(units(yaw));
            let (x, z) = Angle::from_units(heading).sin_cos();
            let (y, horizontal) = Angle::from_units(units(pitch)).sin_cos();
            let velocity = [x * horizontal, y, z * horizontal].map(|v| v * (5200. / 60.));
            let angles = [units(-pitch), heading, 0];
            let body = OwnedEffect::emit(
                port::FX_BLADE,
                Anchor::ScaledWorld {
                    position,
                    angles,
                    scale: 1.,
                },
            );
            if !body.active() {
                continue;
            }
            // Approximate the OL 0.8 m volume using GU's retained 112 cm sphere.
            let contact = ctx.spawn_world_attack(&WorldAttack {
                row: 8,
                yaw: heading,
                position,
                scale: 80. / 112.,
                delay: 0.,
                elapsed: 0.,
                damage_flags: 0,
            });
            self.shots.push(Blade {
                position,
                velocity,
                angles,
                age: 0.,
                landed: None,
                will_hatch,
                body,
                contact,
            });
        }
    }

    pub fn update(&mut self, ctx: &mut MonsterContext<'_>, clear: bool) {
        let dt = mhgu_sdk::combat::collision::scene_frames().clamp(0., 3.);
        let clear = clear || !ctx.in_active_area();
        self.shots.retain_mut(|b| {
            if !clear && (dt == 0. || b.advance(ctx, dt)) {
                return true;
            }
            b.cancel(ctx);
            false
        });
    }
}

impl Blade {
    fn cancel(&mut self, ctx: &mut MonsterContext<'_>) {
        if let Some(id) = self.contact.take() {
            ctx.cancel_world_attack(id);
        }
    }

    fn advance(&mut self, ctx: &mut MonsterContext<'_>, dt: f32) -> bool {
        let last = self.age;
        self.age += dt;
        if let Some(landed) = self.landed {
            if self.age - landed >= LANDED_FUSE_FRAMES {
                let can_hatch = self.will_hatch
                    && crate::hatchlings::alive_count() < crate::hatchlings::MAX_BUTTERFLIES;
                if can_hatch
                    && crate::hatchlings::hatch_from_blade(ctx, self.position, self.angles[1])
                {
                    // Randomly selected feather hatches into a Starlight Butterfly (real m028_start.caf)!
                    unsafe {
                        port::effects().emit(
                            port::FX_LIFT,
                            Anchor::World(self.position, self.angles[1]),
                        );
                        port::effects().emit(
                            port::FX_MOTES,
                            Anchor::World(self.position, self.angles[1]),
                        );
                    }
                } else {
                    // All other feathers (and ALL feathers at max cap 5) explode with blow-away AoE!
                    let blast_pos = [self.position[0], self.position[1] + 50.0, self.position[2]];
                    ctx.world_attack_at(HDE_FEATHER_BLAST, blast_pos, 1.0, 0.0, 0.0);
                    unsafe {
                        port::effects().emit(
                            port::FX_BLADE_HIT,
                            Anchor::World(self.position, self.angles[1]),
                        );
                        port::effects().emit(
                            port::FX_RING,
                            Anchor::ScaledWorld {
                                position: [self.position[0], self.position[1] - 34.0, self.position[2]],
                                angles: [0; 3],
                                scale: 0.72,
                            },
                        );
                    }
                    port::SOUND.play_monster_at(ctx, port::SE_LANDING, self.position);
                }
                return false;
            }
            return self.body.pose(self.position, self.angles);
        }
        // Bound flight to the playable area. Stationary 290 has no lingering damage.
        if self.age > 60. {
            return false;
        }
        let mut next = core::array::from_fn(|i| self.position[i] + self.velocity[i] * dt);
        let floor = ctx.character().floor_at(next).unwrap_or(ctx.ground_height());
        if next[1] <= floor + 40. || ctx.terrain_blocks_path(self.position, next) == Some(true) {
            if next[1] <= floor + 40. {
                next[1] = floor + 40.;
            } else {
                next = self.position;
            }
            self.cancel(ctx);
            unsafe {
                port::effects().emit(port::FX_BLADE_HIT, Anchor::World(next, self.angles[1]));
            }
            self.landed = Some(self.age);
            self.angles[0] = units(40);
        } else if (last / 3.) as u32 != (self.age / 3.) as u32 {
            unsafe {
                port::effects().emit(port::FX_TRAIL, Anchor::World(next, self.angles[1]));
            }
        }
        self.position = next;
        if !self.body.pose(next, self.angles) {
            return false;
        }
        if let Some(id) = self.contact {
            if !ctx.sustain_world_attack_swept(id, next) {
                ctx.sustain_world_attack(id, next);
            }
        }
        true
    }
}
