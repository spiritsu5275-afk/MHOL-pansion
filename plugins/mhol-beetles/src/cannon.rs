use super::*;
use unit::OwnedEffect;

// Monster-only routes appended after the ordinary and broken-horn projectiles.
const CHARGE: usize = 52;
const MUZZLE: usize = 54;
const RAGE: usize = 56;

#[derive(Default)]
pub(super) struct Attached {
    effect: OwnedEffect,
    age: f32,
    route: usize,
    retry: f32,
}

impl Attached {
    fn follow(&mut self, ctx: &MonsterContext<'_>, route: usize, p: Point, dt: f32) {
        let aura = matches!(route, RAGE | 83);
        self.age += dt;
        self.retry -= dt;
        // The XML emitters already schedule their own bursts and rotation.
        if route != self.route || self.age >= if aura { 120. } else { 128. } {
            self.retry = 0.;
            self.effect = OwnedEffect::default();
            self.age = 0.;
            self.route = route;
        }
        let yaw = ctx.yaw();
        if self.effect.move_to(p, yaw) || self.retry > 0. {
            return;
        }
        let k = match route {
            takeoff::CHARGE if red(ctx) => 97, // OL Railgun_II, 1.5x, 105 samples
            _ => route + red(ctx) as usize,
        };
        self.effect = OwnedEffect::emit_from(effects(ctx), k, Anchor::World(p, yaw));
        if !self.effect.active() {
            // The release observer is optional. Do not keep a long-lived,
            // untracked charge hanging in space if the service is absent.
            fx(ctx, if aura { k } else { 38 + red(ctx) as usize }, p, yaw);
            // Untracked aura layers already run for 120 frames.
            self.retry = if aura { 120. } else { 8. };
        }
    }
}

#[derive(Default)]
pub struct Lights {
    pub(super) horn: Attached,
    aura: Attached,
}

// em049_d1 tip vertex relative to HD00 in the GU bind pose (cm).
pub fn tip(ctx: &MonsterContext<'_>) -> Option<Point> {
    if with_state(ctx, |s| s.horn != 0).unwrap_or(true) { return None; }
    let m = ctx.character().joint_transform(10)?;
    let p: Point = core::array::from_fn(|i| {
        m[12+i] - 0.3744555*m[i] + 120.47842*m[4+i] + 211.00606*m[8+i]
    });
    p.iter().all(|v| v.is_finite()).then_some(p)
}

pub fn origin(ctx: &MonsterContext<'_>, head: Point, fallback: Point) -> Point {
    let p = tip(ctx).unwrap_or(fallback);
    if ctx.terrain_blocks_path(head,p)==Some(true) {head} else {p}
}

fn charge_position(ctx: &MonsterContext<'_>) -> Point {
    tip(ctx).or_else(|| ctx.character().joint_position(10))
        .unwrap_or_else(|| ctx.character().position())
}

pub fn tick(ctx: &MonsterContext<'_>, a: ActionId, dt: f32, clear: bool) {
    let active = !clear && ctx.in_active_area();
    let intact = with_state(ctx, |s| s.horn == 0).unwrap_or(false);
    let windup = active
        && intact
        && a.group == 3
        && matches!(a.slot, 157 | 253)
        && !ctx.entering_action()
        && ctx.character().motion_sample() >= 6.;
    let lift = active
        && intact
        && a.group == 3
        && matches!(a.slot, 159 | 252)
        && !ctx.entering_action()
        && (76.0..176.).contains(&ctx.character().motion_sample());
    let angry = active && enraged(ctx);
    let Some((mut lights, clip)) = with_state(ctx, |s| (core::mem::take(&mut s.lights), s.clip))
    else {
        return;
    };
    // Never call the particle manager while holding the actor-state lock.
    let sample = ctx.character().motion_sample();
    let heavy = active
        && intact
        && a.group == 3
        && !ctx.entering_action()
        && match clip {
            43 => sample >= 40. && sample < if a.slot == 171 { 113. } else { 114. },
            51 => (40.0..114.).contains(&sample),
            129 => red(ctx) && (107.0..126.).contains(&sample),
            _ => false,
        };
    if lift && clip == 31 {
        lights
            .horn
            .follow(ctx, takeoff::CHARGE, charge_position(ctx), dt);
    } else if (windup && clip == 29) || heavy {
        lights.horn.follow(ctx, CHARGE, charge_position(ctx), dt);
    } else {
        lights.horn = Attached::default();
    }
    if angry {
        let p = ctx.character().joint_position(0).unwrap_or_else(|| {
            let mut p = ctx.character().position();
            p[1] += 110.;
            p
        });
        let route = if !red(ctx) && a.group == 3 && a.slot == 226 {
            83
        } else {
            RAGE
        };
        lights.aura.follow(ctx, route, p, dt);
    } else {
        lights.aura = Attached::default();
    }
    with_state(ctx, |s| s.lights = lights);
}

pub fn discharge(ctx: &MonsterContext<'_>, p: Point, vertical: f32, horizontal: f32) {
    if !ctx.in_active_area() {
        return;
    }
    let pitch = (-libm::atan2f(vertical, horizontal) * (32768. / core::f32::consts::PI)) as i32;
    let anchor = Anchor::RotatedWorld(p, [pitch as u16, ctx.yaw(), 0]);
    unsafe { effects(ctx).emit(MUZZLE + red(ctx) as usize, anchor) };
}
