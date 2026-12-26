use super::*;
use mhgu_sdk::monster::world::WorldAttack;
use unit::OwnedEffect;

pub const CHARGE: usize = 58;
const MUZZLE: usize = 59;
const BOLT: usize = 60;
const BURST: usize = 61;
const BLAST_RADIUS: f32 = 500.;
const LIFE: f32 = 60.;

pub struct Shot {
    pos: Point,
    velocity: Point,
    angles: [u16; 3],
    radius: f32,
    age: f32,
    model: OwnedEffect,
}

fn offset(p: Point, v: Point, t: f32) -> Point {
    core::array::from_fn(|i| p[i] + t * v[i])
}

fn floor(ctx: &MonsterContext<'_>, p: Point) -> f32 {
    // Probe from above the endpoint, even if the current tick went below ground.
    ctx.character()
        .floor_at([p[0], p[1] + 150., p[2]])
        .filter(|f| f.is_finite())
        .unwrap_or_else(|| ctx.ground_height())
}

pub fn lock(ctx: &MonsterContext<'_>) {
    // End of Attack_Railgun_II_Aim. Only the frontal branch uses TargetAttackPos.
    let aim = if matches!(ctx.current_action().slot, 159 | 171)
        && target(ctx).is_some_and(|(_, d, _)| d.unsigned_abs() < 5462)
    {
        live_target(ctx, &ctx.hunters_in_area()).map(|(_, p)| p)
    } else {
        None
    };
    with_state(ctx, |s| s.takeoff_aim = aim);
}

pub fn fire(ctx: &mut MonsterContext<'_>) {
    if !ctx.in_active_area() || ctx.health().0 == 0 {
        return;
    }
    let Some((aim, horn)) = with_state(ctx, |s| {
        (s.takeoff_aim.take(), core::mem::take(&mut s.lights.horn))
    }) else {
        return;
    };
    drop(horn);
    let chara = ctx.character();
    let yaw = Angle::from_units(ctx.yaw());
    let (x, z) = yaw.sin_cos();
    // OL HD00 offset (0,2,1) in character axes. Preserve the head's altitude
    // when the motion is sampled late during the downward head flick.
    let head = chara.joint_position(10).unwrap_or_else(|| {
        let [a, b, c] = chara.position();
        [a + 115. * x, b + 264., c + 115. * z]
    });
    let p = cannon::origin(ctx,head,[head[0]+200.*x,head[1]+100.,head[2]+200.*z]);
    let fixed = ctx.current_action().slot == 252;
    let (v, radius) = if fixed {
        // railgun_ii: 150 m/s, -70 degrees, no horizontal target correction.
        let f = 250. * libm::cosf(70f32.to_radians());
        ([f * x, -250. * libm::sinf(70f32.to_radians()), f * z], 50.)
    } else {
        // railgun_iii: magnitude of (0,20,-90) m/s. Lock once, no homing.
        let mut velocity = [x * 20., -90., z * 20.];
        if let Some(q) = aim {
            let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
            let length = spheres::dist(q, p);
            if length > 1. && d[0] * x + d[2] * z > 0. {
                velocity = d.map(|n| n * libm::sqrtf(8500.) / length);
            }
        }
        (velocity.map(|n| n * (100. / 60.)), 120.)
    };
    let bearing = Bearing::between_xz((0., 0.), (v[0], v[2]));
    let pitch = (-libm::atan2f(v[1], bearing.distance) * (32768. / core::f32::consts::PI)) as i32;
    let angles = [pitch as u16, bearing.yaw.units(), 0];
    let anchor = Anchor::RotatedWorld(p, angles);
    unsafe { effects(ctx).emit(MUZZLE, anchor) };
    let shot = Shot {
        pos: p,
        velocity: v,
        angles,
        radius,
        age: 0.,
        model: OwnedEffect::emit_from(effects(ctx), BOLT, anchor),
    };
    drop(with_state(ctx, |s| s.takeoff.replace(shot)));
}

// Sweep against a vertical hunter proxy. This only selects the first impact
// position. GU handles guard, evasion, resistance and damage at the burst.
pub(super) fn intercept(p: Point, step: Point, q: Point, radius: f32) -> Option<f32> {
    let r = radius + 35.;
    let t = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let mut first = 2.;
    for h in [35., 135., 0.] {
        let (y, vy) = if h == 0. {
            (0., 0.)
        } else {
            (t[1] - h, step[1])
        };
        let a = step[0] * step[0] + step[2] * step[2] + vy * vy;
        let b = t[0] * step[0] + t[2] * step[2] + y * vy;
        let c = t[0] * t[0] + t[2] * t[2] + y * y - r * r;
        let disc = b * b - a * c;
        let u = if c <= 0. {
            0.
        } else if disc >= 0. && a > 0.0001 {
            (-b - libm::sqrtf(disc)) / a
        } else {
            continue;
        };
        if (0. ..=1.).contains(&u)
            && u < first
            && (h != 0. || (35. ..=135.).contains(&(t[1] + step[1] * u)))
        {
            first = u;
        }
    }
    (first <= 1.).then_some(first)
}

pub fn step(ctx: &mut MonsterContext<'_>, dt: f32, clear: bool) {
    let Some(mut shot) = with_state(ctx, |s| s.takeoff.take()).flatten() else {
        return;
    };
    if clear || !ctx.in_active_area() {
        return;
    }
    let p = shot.pos;
    let frames = dt.min(LIFE - shot.age);
    shot.age += frames;
    let delta = shot.velocity.map(|v| v * frames);
    let mut contact: f32 = 1.;
    let mut burst = shot.age >= LIFE;
    for q in ctx.hunters_in_area().iter().flatten() {
        if let Some(u) = intercept(p, delta, *q, shot.radius) {
            contact = contact.min(u);
            burst = true;
        }
    }
    let blocked = |u: f32| {
        let end = offset(p, delta, u);
        end[1] <= floor(ctx, end) || ctx.terrain_blocks_path(p, end) == Some(true)
    };
    if blocked(contact) {
        // First solid surface, including intervening walls. Do not leave
        // the explosion below the floor or at the previous tick's position.
        let mut lo = 0.;
        for _ in 0..8 {
            let mid = (lo + contact) * 0.5;
            if blocked(mid) {
                contact = mid;
            } else {
                lo = mid;
            }
        }
        contact = lo;
        burst = true;
    }
    let mut end = offset(p, delta, contact);
    if burst {
        let f = floor(ctx, end);
        if end[1] < f + 3. {
            end[1] = f;
        }
        drop(shot.model);
        // Row 9 uses a 325 cm sphere and carries OL 20765 / positive charge.
        // Exactly one native serial per grenade, including a direct hit.
        ctx.spawn_world_attack(&WorldAttack {
            row: 9,
            yaw: shot.angles[1],
            position: end,
            scale: BLAST_RADIUS / 325.,
            delay: 0.,
            elapsed: 0.,
            damage_flags: 0,
        });
        burst_fx(ctx, BURST, end, shot.angles[1]);
        crate::sound_bank(ctx).play_monster_at(ctx, 16, end);
    } else {
        shot.pos = end;
        if !shot.model.pose(end, shot.angles) {
            shot.model =
                OwnedEffect::emit_from(effects(ctx), BOLT, Anchor::RotatedWorld(end, shot.angles));
        }
        drop(with_state(ctx, |s| s.takeoff.replace(shot)));
    }
}
