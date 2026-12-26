//! Scarlet Funnel is centred on its owner, independent of hunter targeting.
use super::*;
use mhgu_sdk::monster::world::WorldAttack;
use unit::OwnedEffect;

const CHARGE: usize = 76;
const WAVE: usize = 77;
const ORB: usize = 78;
const BURST: usize = 79;

#[derive(Default)]
struct Orb {
    pos: Point,
    model: OwnedEffect,
    ending: OwnedEffect,
    contact: Option<u32>,
    refresh: f32,
}

#[derive(Default)]
pub struct Funnel {
    charge: OwnedEffect,
    rays: OwnedEffect,
    orbs: [Option<Orb>; 3],
    phase: f32,
    elapsed: f32,
    moving: bool,
}

fn center(ctx: &MonsterContext<'_>) -> Point {
    let [x, y, z] = ctx.character().position();
    let (sin, cos) = Angle::from_units(ctx.yaw()).sin_cos();
    // Wave: MH_ROOT (0,-1,0), not the centre of the blue shield.
    [x - 100. * sin, y, z - 100. * cos]
}

impl Funnel {
    fn angle(&self, i: usize) -> f32 {
        // Integrate angular velocity (2000/60)/r as r grows by 50/18 cm
        // per frame. The last position must agree across refresh rates.
        self.phase
            + 12. * libm::log1pf(self.elapsed / 144.)
            + i as f32 * (core::f32::consts::TAU / 3.)
    }
    fn position(&self, ctx: &MonsterContext<'_>, i: usize) -> Point {
        let [x, y, z] = ctx.character().position();
        let a = self.angle(i);
        let radius = 400. + self.elapsed * (50. / 18.);
        [
            x + radius * libm::sinf(a),
            y + 150.,
            z + radius * libm::cosf(a),
        ]
    }
}

pub fn marker(ctx: &mut MonsterContext<'_>, clip: u16, t: u32, sample: f32) {
    if !red(ctx) || !ctx.in_active_area() || ctx.health().0 == 0 {
        return;
    }
    let yaw = ctx.yaw();
    match (clip, t) {
        (136, 3 | 159) => crate::sound_bank(ctx).play_monster(ctx, 24),
        (136, 5) => crate::sound_bank(ctx).play_monster(ctx, 10),
        (136, 15) => crate::sound_bank(ctx).play_monster(ctx, 21),
        (136, 30) => {
            let p = center(ctx);
            let charge = OwnedEffect::emit_from(effects(ctx), CHARGE, Anchor::World(p, yaw));
            if !charge.active() {
                fx(ctx, CHARGE, p, yaw);
            }
            let field = Funnel {
                charge,
                rays: OwnedEffect::emit_from(effects(ctx),107,Anchor::World(ctx.character().joint_position(10).unwrap_or(p),yaw)),
                phase: yaw as f32 * (core::f32::consts::TAU / 65536.),
                ..Funnel::default()
            };
            drop(with_state(ctx, |s| s.funnel.replace(field)));
        }
        (136, 39 | 66 | 93) => {
            let i = ((t - 39) / 27) as usize;
            let Some(mut field) = with_state(ctx, |s| s.funnel.take()).flatten() else {
                return;
            };
            let p = field.position(ctx, i);
            fx(ctx, 15, p, yaw);
            let model = OwnedEffect::emit_from(effects(ctx), ORB, Anchor::World(p, yaw));
            field.orbs[i] = Some(Orb {
                pos: p,
                refresh: if model.active() { 360. } else { 0. },
                model,
                ending: OwnedEffect::default(),
                contact: None,
            });
            drop(with_state(ctx, |s| s.funnel.replace(field)));
        }
        (136, 165) => {
            drop(with_state(ctx, |s| {
                s.funnel.as_mut().map(|f| core::mem::take(&mut f.charge))
            }));
            fx(ctx, WAVE, center(ctx), yaw);
            crate::sound_bank(ctx).play_monster(ctx, 15);
        }
        (136, 173) => {
            ctx.world_attack_at(12, center(ctx), 1., 0., 0.);
        }
        (136, 177) => {
            with_state(ctx, |s| {
                if let Some(f) = s.funnel.as_mut() {
                    f.moving = true;
                    f.elapsed = (sample - 177.).max(0.);
                }
            });
        }
        (139, 59) => crate::sound_bank(ctx).play_monster(ctx, 25),
        (139, 88) => {
            if let Some(mut field) = with_state(ctx, |s| s.funnel.take()).flatten() {
                for b in field.orbs.iter_mut().flatten() {
                    b.ending = OwnedEffect::emit_from(effects(ctx), 43, Anchor::World(b.pos, yaw));
                }
                drop(with_state(ctx, |s| s.funnel.replace(field)));
            }
        }
        _ => {}
    }
}

fn retire(ctx: &mut MonsterContext<'_>, field: Funnel, burst: bool) {
    let angry = burst && enraged(ctx);
    let yaw = ctx.yaw();
    let directions = [field.angle(0), field.angle(1), field.angle(2)];
    for (direction, ball) in directions.into_iter().zip(field.orbs) {
        let Some(ball) = ball else {
            continue;
        };
        if let Some(id) = ball.contact {
            ctx.cancel_world_attack(id);
        }
        let p = ball.pos;
        drop(ball.model);
        drop(ball.ending);
        if !burst {
            continue;
        }
        burst_fx(ctx, BURST, p, yaw);
        crate::sound_bank(ctx).play_monster_at(ctx, 16, p);
        // Release all contacts at the last sampled positions. No targeting,
        // proximity fuse, or new owner position after the motion ends.
        ctx.world_attack_at(
            if angry { 17 } else { 10 },
            p,
            if angry { 300. / 325. } else { 1. },
            0.,
            0.,
        );
        if angry {
            spheres::scatter(ctx, p, direction);
        }
    }
}

pub fn tick(ctx: &mut MonsterContext<'_>, a: ActionId, dt: f32, reset: bool) {
    let Some(mut f) = with_state(ctx, |s| s.funnel.take()).flatten() else {
        return;
    };
    if reset || a.group != 3 || !matches!(a.slot, 162 | 244) || !ctx.in_active_area() {
        retire(ctx, f, false);
        return;
    }
    f.rays.move_to(ctx.character().joint_position(10).unwrap_or_else(||center(ctx)),ctx.yaw());
    f.charge.move_to(center(ctx), ctx.yaw());
    if f.moving {
        // MoveSurrond_Step2: 20 m/s, +0.5 m of radius every 0.3 s.
        f.elapsed += dt;
    }
    for i in 0..3 {
        let p = f.position(ctx, i);
        let Some(b) = f.orbs[i].as_mut() else {
            continue;
        };
        b.pos = p;
        let yaw = ctx.yaw();
        b.ending.move_to(p, yaw);
        b.refresh -= dt;
        if b.refresh <= 0. || (b.model.active() && !b.model.move_to(p, yaw)) {
            b.model = OwnedEffect::emit_from(effects(ctx), ORB, Anchor::World(p, yaw));
            b.refresh = if b.model.active() {
                360.
            } else {
                fx(ctx, 43, p, yaw);
                6.
            };
        }
        if f.moving {
            if let Some(id) = b.contact {
                if !ctx.sustain_world_attack_swept(id, p) {
                    ctx.sustain_world_attack(id, p);
                }
            } else {
                b.contact = ctx.spawn_world_attack(&WorldAttack {
                    row: 18,
                    yaw,
                    position: p,
                    scale: 80. / 86.,
                    delay: 0.,
                    elapsed: 0.,
                    damage_flags: 0,
                });
            }
        }
    }
    // Check the final clip's end flag on guests as well as the host.
    if with_state(ctx, |s| s.clip) == Some(139) && ctx.character().motion_ended() {
        retire(ctx, f, true);
    } else {
        drop(with_state(ctx, |s| s.funnel.replace(f)));
    }
}
