use super::*;
use mhgu_sdk::monster::world::WorldAttack;
use unit::OwnedEffect;
const FAN: usize = 73;
const IMPACT: usize = 74;
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Wheel,
    Current,
    Mine,
    Orbit,
    Scatter,
    Cannon,
    Ground,
}
struct Ball {
    shots: u8,
    next: f32,
    broken: bool,
    kind: Kind,
    sign: i8,
    p: Point,
    vel: Point,
    angle: f32,
    age: f32,
    delay: f32,
    ttl: f32,
    row: u16,
    scale: f32,
    hit: Option<u32>,
    model: OwnedEffect,
}
#[derive(Default)]
pub struct Field {
    balls: [Option<Ball>; 16],
}
pub fn dist(a: Point, b: Point) -> f32 {
    libm::sqrtf(
        (a[0] - b[0]) * (a[0] - b[0])
            + (a[1] - b[1]) * (a[1] - b[1])
            + (a[2] - b[2]) * (a[2] - b[2]),
    )
}
fn circle(p: Point, r: f32, y: f32, a: f32) -> Point {
    [p[0] + r * libm::sinf(a), p[1] + y, p[2] + r * libm::cosf(a)]
}
fn add(ctx: &MonsterContext<'_>, b: Ball) {
    let p = b.p;
    let sign = b.sign;
    let k = b.kind;
    let ok = with_state(ctx, |s| {
        if let Some(q) = s.orbs.balls.iter_mut().find(|q| q.is_none()) {
            *q = Some(b);
            true
        } else {
            false
        }
    });
    if ok == Some(true) && matches!(k, Kind::Mine | Kind::Orbit) {
        fx(ctx, if sign > 0 { 14 } else { 11 }, p, ctx.yaw())
    }
}
fn make(kind: Kind, p: Point, sign: i8, angle: f32, delay: f32) -> Ball {
    Ball {
        shots: 0,
        next: 0.,
        broken: false,
        kind,
        p,
        sign,
        angle,
        age: 0.,
        delay,
        ttl: delay + 150.,
        vel: [0.; 3],
        row: if sign > 0 { 7 } else { 14 },
        scale: 1.,
        hit: None,
        model: OwnedEffect::default(),
    }
}
pub fn ring(ctx: &MonsterContext<'_>, n: usize, negative: bool) {
    for i in 0..n {
        let a = i as f32 * core::f32::consts::TAU / n as f32;
        add(
            ctx,
            make(
                Kind::Orbit,
                circle(ctx.character().position(), 350., 210., a),
                if negative { -1 } else { 1 },
                a,
                300.,
            ),
        )
    }
}
fn flight_route(b: &Ball, scarlet: bool) -> usize {
    if b.kind == Kind::Current {
        return if b.sign > 0 { 91 } else { 92 };
    }
    if b.kind == Kind::Wheel {
        return if b.sign > 0 { 41 } else { 40 };
    }
    if b.kind == Kind::Scatter {
        80
    } else if b.kind == Kind::Ground {
        FAN
    } else {
        (match b.row {
            9 => 48,
            8 => 48,
            _ => 50,
        }) + scarlet as usize
    }
}

// A detonation projectile creates its sole damage contact at first impact.
// Penetrating projectiles instead keep the same swept serial in flight.
fn launch(ctx: &mut MonsterContext<'_>, mut b: Ball) {
    let yaw = Bearing::between_xz((0., 0.), (b.vel[0], b.vel[2]))
        .yaw
        .units();
    let route = flight_route(&b, red(ctx));
    let free = with_state(ctx, |s| {
        s.orbs.balls.iter().position(Option::is_none).or_else(|| {
            s.orbs.balls.iter().position(|v| {
                v.as_ref()
                    .is_some_and(|q| matches!(q.kind, Kind::Mine | Kind::Orbit))
            })
        })
    })
    .flatten();
    let Some(i) = free else { return };
    if !matches!(b.kind, Kind::Cannon | Kind::Wheel) {
        b.hit = ctx.spawn_world_attack(&WorldAttack {
            row: b.row,
            yaw,
            position: b.p,
            scale: b.scale,
            delay: 0.,
            elapsed: 0.,
            damage_flags: 0,
        });
    }
    b.model = OwnedEffect::emit_from(effects(ctx), route, Anchor::World(b.p, yaw));
    let old = with_state(ctx, |s| s.orbs.balls[i].replace(b));
    drop(old);
}
pub fn fan(ctx: &mut MonsterContext<'_>, mut p: Point) {
    if !red(ctx) {
        return;
    }
    let tip = cannon::tip(ctx);
    p[1] = ctx.character().floor_at(p).unwrap_or(ctx.ground_height()) + 120.;
    if let Some(q) = tip {
        // One horn flash for the fan. The five ground rounds retain their own trajectories.
        let pitch = -libm::atan2f(p[1]-q[1], 600.);
        let rot = [(pitch * (32768. / core::f32::consts::PI)) as i32 as u16,ctx.yaw(),0];
        unsafe { effects(ctx).emit(55,Anchor::RotatedWorld(q,rot)) };
    }
    crate::sound_bank(ctx).play_monster_at(ctx, 17, p);
    // Preserve the requested five shots. Extend the OL -13/0/+13 degree fan.
    for i in -2..=2 {
        let (x, z) = Angle::from_units(ctx.yaw()).offset(2367 * i).sin_cos();
        let mut b = make(Kind::Ground, p, 0, 0., 0.);
        b.row = 13;
        b.scale = 120. / 72.;
        b.ttl = 75.;
        b.vel = [x * 100. / 3., 0., z * 100. / 3.];
        launch(ctx, b);
    }
}
pub fn scatter(ctx: &mut MonsterContext<'_>, p: Point, angle: f32) {
    for i in 0..4 {
        let a = angle + i as f32 * core::f32::consts::FRAC_PI_2;
        let mut b = make(Kind::Scatter, p, 0, a, 0.);
        b.row = 13;
        b.scale = 50. / 72.;
        b.ttl = 60.;
        b.vel = [25. * libm::sinf(a), 0., 25. * libm::cosf(a)];
        launch(ctx, b);
    }
}
fn local(ctx: &MonsterContext<'_>, right: f32, up: f32, forward: f32) -> Point {
    let (s, c) = Angle::from_units(ctx.yaw()).sin_cos();
    [right * c + forward * s, up, forward * c - right * s]
}
fn plus(a: Point, b: Point) -> Point {
    core::array::from_fn(|i| a[i] + b[i])
}
pub fn tail(ctx: &MonsterContext<'_>, clip: u16, t: u32) {
    if t == 153 {
        with_state(ctx, |s| {
            for b in s
                .orbs
                .balls
                .iter_mut()
                .flatten()
                .filter(|b| b.kind == Kind::Mine)
            {
                b.delay = b.age;
            }
        });
        return;
    }
    let (x, h) = match (clip, t) {
        (_, 96) => (-200., 150.),
        (45, 113) => (0., 170.),
        _ => (200., 160.),
    };
    let p = plus(ctx.character().position(), local(ctx, x, h, 200.));
    let mut b = make(Kind::Mine, p, -1, 0., (153 - t) as f32);
    b.ttl = 1200.;
    add(ctx, b)
}
pub fn roulette(ctx: &mut MonsterContext<'_>, c: u16, t: u32) {
    if !matches!(
        (c, t),
        (42, 98 | 108 | 110 | 114 | 118) | (32 | 134, 180 | 198)
    ) {
        return;
    }
    let positive = matches!(t, 110 | 114 | 118 | 198);
    if positive && with_state(ctx, |s| s.horn >= 2) == Some(true) {
        return;
    }
    let emit =
        |ctx: &mut MonsterContext<'_>, offset: Point, dir: Point, speed: f32, vz: f32, r: f32| {
            let p = plus(
                ctx.character().position(),
                local(ctx, offset[0], offset[2], offset[1]),
            );
            let speed = speed * (100. / 60.) / dist(dir, [0.; 3]).max(0.001);
            let mut b = make(Kind::Wheel, p, if positive { 1 } else { -1 }, 0., 0.);
            b.vel = local(
                ctx,
                dir[0] * speed,
                dir[2] * speed + vz * (100. / 60.),
                dir[1] * speed,
            );
            b.scale = r;
            b.ttl = 240.;
            launch(ctx, b);
        };
    if positive {
        let (z, h, d) = match t {
            110 => (-250., 500., -1.3),
            114 => (-350., 400., -0.7),
            _ => (-200., 150., -0.2),
        };
        emit(ctx, [0., z, h], [0., d, -1.], 40., 0., 100.);
    } else if t == 108 {
        for (x, v, h) in [
            (0., 1., 16.),
            (1.3, 4., 14.),
            (-1.3, 4., 15.),
            (1., 7., 17.),
            (-1., 7., 13.),
        ] {
            emit(ctx, [0., 0., 450.], [x, -1., 0.], v, h, 100.);
        }
    } else {
        for (x, v) in [(0., 22.), (-1., 18.), (1., 16.)] {
            emit(ctx, [0., 0., 400.], [x, 1., -1.5], v, 0., 150.);
        }
    }
}
pub fn command(ctx: &MonsterContext<'_>, negative: bool, angry: bool) {
    // The shield signals existing single-ball actors. It never summons a ring.
    with_state(ctx, |s| {
        for b in s
            .orbs
            .balls
            .iter_mut()
            .flatten()
            .filter(|b| matches!(b.kind, Kind::Orbit | Kind::Mine))
        {
            if (b.sign < 0) == negative || !negative {
                b.shots = if angry { 2 } else { 1 };
                b.next = b.age + 3.;
            }
        }
    });
}
fn current(ctx: &mut MonsterContext<'_>, p: Point, sign: i8, mut q: Point) {
    q[1] += 85.;
    let k = (100. / 3.) / dist(p, q).max(1.);
    let mut b = make(Kind::Current, p, sign, 0., 0.);
    b.row = if sign > 0 { 18 } else { 19 };
    b.scale = 50. / 86.;
    b.ttl = 1200.;
    b.vel = core::array::from_fn(|i| (q[i] - p[i]) * k);
    fx(ctx, if sign > 0 { 29 } else { 45 }, p, ctx.yaw());
    launch(ctx, b);
}
pub fn slash(ctx: &mut MonsterContext<'_>, combo: bool, t: u32) {
    let mut p = ctx
        .character()
        .joint_position(10)
        .unwrap_or(ctx.character().position());
    let (x, z) = if !combo {
        p = plus(p, local(ctx, -100., 0., 200.));
        (-50., 0.)
    } else if t == 90 {
        (35., 35.)
    } else {
        (-35., 20.)
    };
    let mut b = make(Kind::Cannon, p, 0, 0., 0.);
    b.row = 8;
    b.scale = 80.;
    b.ttl = 60.;
    b.vel = local(ctx, x * 100. / 60., 0., z * 100. / 60.);
    launch(ctx, b);
}
pub fn fire(ctx: &mut MonsterContext<'_>, mut head: Point, angled: bool, heavy: bool) {
    let r = red(ctx);
    let mut b = make(Kind::Cannon, head, 0, 0., 0.);
    b.ttl = 60.;
    if heavy {
        let p = plus(head, local(ctx, 0., 100., 200.));
        head = cannon::origin(ctx,head,p);
        b.p = head;
        b.row = 9;
        if !angled && matches!(ctx.current_action().slot, 159 | 171) {
            // OL railgun_iii locks once when the aim node ends. Preserve
            // the magnitude of its local (0,20,-90) m/s vector.
            b.scale = 120.;
            b.vel = local(ctx, 0., -150., 100. / 3.);
            if let Some(q) = with_state(ctx, |s| s.takeoff_aim.take()).flatten() {
                let d = dist(q, head);
                let f = local(ctx, 0., 0., 1.);
                if d > 1. && (q[0] - head[0]) * f[0] + (q[2] - head[2]) * f[2] > 0. {
                    b.vel = core::array::from_fn(|j| {
                        (q[j] - head[j]) * libm::sqrtf(8500.) * (100. / 60.) / d
                    });
                }
            }
        } else {
            b.scale = 50.;
            let pitch = if angled { 47f32 } else { 70f32 }.to_radians();
            b.vel = local(ctx, 0., -250. * libm::sinf(pitch), 250. * libm::cosf(pitch));
        }
        let muzzle = match (r,ctx.current_action().slot) {
            (true,159 | 252) => 98, // same OL 2x event transform as route 59
            (true,_) => 22,
            _ => 19,
        };
        let direction = Bearing::between_xz((0.,0.),(b.vel[0],b.vel[2]));
        let tilt = (-libm::atan2f(b.vel[1],direction.distance)*(32768./core::f32::consts::PI)) as i32;
        unsafe { effects(ctx).emit(muzzle, Anchor::RotatedWorld(head,[tilt as u16,direction.yaw.units(),0])) };

    } else {
        head = cannon::origin(ctx,head,head);
        b.p = head;
        let angry = ctx.current_action().slot == 253;
        let target = live_target(ctx, &ctx.hunters_in_area());
        let negative =
            target.is_some_and(|(i, _)| with_state(ctx, |s| s.charge[i].0 < 0) == Some(true));
        let speed = if angry { 150. } else { 100. };
        let slope = target
            .map_or(0., |(_, p)| {
                (p[1] + 70. - head[1]) / libm::hypotf(p[0] - head[0], p[2] - head[2]).max(180.)
            })
            .clamp(-1., 0.5);
        let h = speed / libm::sqrtf(1. + slope * slope);
        b.vel = local(ctx, 0., slope * h, h);
        b.row = 8;
        b.scale = if angry && !negative { 200. } else { 120. };
        cannon::discharge(ctx, head, b.vel[1], h);
    }
    launch(ctx, b);
}
fn advance(ctx: &MonsterContext<'_>, b: &mut Ball, dt: f32, hunters: &[Option<Point>; 4]) -> bool {
    let gravity = if b.kind == Kind::Wheel && b.sign < 0 {
        30. * 100. / 3600.
    } else {
        0.
    };
    let mut step = b.vel.map(|v| v * dt);
    step[1] -= 0.5 * gravity * dt * dt;
    b.vel[1] -= gravity * dt;
    let mut contact = 1f32;
    if matches!(b.kind, Kind::Cannon | Kind::Wheel) {
        for q in hunters.iter().flatten() {
            if let Some(u) = takeoff::intercept(b.p, step, *q, b.scale) {
                contact = contact.min(u);
            }
        }
    }
    let ground = b.kind == Kind::Ground;
    let prev = b.p;
    let flight = |t: f32| -> Point { core::array::from_fn(|i| prev[i] + step[i] * t) };
    let sample = |t: f32| {
        let mut p = flight(t);
        // Probe from above the segment to include fast descending shots.
        let floor = ctx
            .character()
            .floor_at([p[0], prev[1].max(p[1]) + 150., p[2]])
            .filter(|v| v.is_finite());
        let solid = if ground {
            p[1] = floor.unwrap_or_else(|| ctx.ground_height()) + 120.;
            (p[1] - prev[1]).abs() > 100.
        } else {
            floor.is_some_and(|f| p[1] < f || (p[1] == f && b.vel[1] < 0.))
        };
        (p, solid || ctx.terrain_blocks_path(prev, p) == Some(true))
    };
    let (mut end, blocked) = sample(contact);
    if blocked {
        let (mut lo, mut hi) = (0., contact);
        end = prev;
        for _ in 0..9 {
            let mid = (lo + hi) * 0.5;
            let (p, hit) = sample(mid);
            if hit {
                hi = mid;
            } else {
                lo = mid;
                end = p;
            }
        }
    }
    b.p = end;
    blocked || contact < 1.
}

fn impact(ctx: &mut MonsterContext<'_>, b: &Ball, heading: u16) {
    let mut p = b.p;
    if b.kind == Kind::Ground {
        p[1] -= 120.;
    } else if let Some(f) = ctx.character().floor_at([p[0], p[1] + 150., p[2]])
        && f.is_finite()
        && p[1] < f + 4.
        && f - p[1] < 100.
    {
        p[1] = f;
    }
    let r = red(ctx);
    let (row, scale, route) = match b.kind {
        Kind::Wheel => (
            if b.sign > 0 { 7 } else { 14 },
            500. / 300.,
            if b.sign > 0 { 13 } else { 10 },
        ),
        Kind::Cannon if b.row == 9 => (
            9,
            if r { 400. / 325. } else { 500. / 325. },
            if r { 93 } else { 61 },
        ),
        Kind::Cannon | Kind::Ground => (7, 1., IMPACT + r as usize),
        _ => return,
    };
    ctx.world_attack_at(row, p, scale, 0., 0.);
    burst_fx(ctx, route, p, heading);
    crate::sound_bank(ctx).play_monster_at(ctx, 16, p);
}

pub fn step(ctx: &mut MonsterContext<'_>, dt: f32, clear: bool) {
    let Some((mut field, signs)) = with_state(ctx, |s| (core::mem::take(&mut s.orbs), s.charge))
    else {
        return;
    };
    if field.balls.iter().all(Option::is_none) {
        return;
    }
    let hunters = ctx.hunters_in_area();
    let center = ctx.character().position();
    let y = ctx.yaw();
    let primary = live_target(ctx, &hunters);
    let mut pending = alloc::vec::Vec::new();
    for slot in &mut field.balls {
        let Some(b) = slot.as_mut() else { continue };
        if clear {
            if let Some(h) = b.hit {
                ctx.cancel_world_attack(h)
            }
            *slot = None;
            continue;
        }
        if b.broken {
            fx(ctx, if b.sign > 0 { 12 } else { 9 }, b.p, y);
            *slot = None;
            continue;
        }
        let prev = b.p;
        let remaining = (b.ttl - b.age).max(0.);
        b.age += dt;
        let mut detonate = remaining <= dt
            && (!matches!(b.kind, Kind::Scatter | Kind::Current) || remaining <= 0.);
        let mut route = if red(ctx) {
            42
        } else if b.sign > 0 {
            41
        } else {
            40
        };
        let moving = matches!(
            b.kind,
            Kind::Cannon | Kind::Ground | Kind::Scatter | Kind::Wheel | Kind::Current
        );
        let mut heading = y;
        if moving {
            route = flight_route(b, red(ctx));
            heading = Bearing::between_xz((0., 0.), (b.vel[0], b.vel[2]))
                .yaw
                .units();
            if remaining > 0. {
                detonate |= advance(ctx, b, dt.min(remaining), &hunters);
            }
            if !detonate && !matches!(b.kind, Kind::Cannon | Kind::Wheel) {
                if let Some(h) = b.hit {
                    if !ctx.sustain_world_attack_swept(h, b.p) {
                        ctx.sustain_world_attack(h, b.p)
                    }
                } else {
                    let yaw = Bearing::between_xz((0., 0.), (b.vel[0], b.vel[2])).yaw;
                    b.hit = ctx.spawn_world_attack(&WorldAttack {
                        row: b.row,
                        yaw: yaw.units(),
                        position: b.p,
                        scale: b.scale,
                        delay: 0.,
                        elapsed: 0.,
                        damage_flags: 0,
                    });
                }
            }
        } else {
            if b.shots > 0 && b.age >= b.next {
                if let Some((_, p)) = primary {
                    pending.push((b.p, b.sign, p));
                }
                b.shots -= 1;
                b.next += 30.;
            }
            if b.age < b.delay {
                if b.kind != Kind::Mine {
                    b.angle += dt * (2000. / 60. / 350.);
                    b.p = circle(center, 350., 210., b.angle);
                }
                if b.age >= b.delay - 24. && b.age - dt < b.delay - 24. {
                    fx(ctx, 37, b.p, y)
                }
            } else {
                let opposite = hunters.iter().enumerate().find_map(|(i, v)| {
                    if signs[i].0 == -b.sign && b.sign != 0 {
                        *v
                    } else {
                        None
                    }
                });
                if let Some(mut q) = opposite {
                    q[1] += 65.;
                    let d = dist(b.p, q).max(1.);
                    let rate = (10. * dt / d).min(1.);
                    for j in 0..3 {
                        b.p[j] += (q[j] - b.p[j]) * rate
                    }
                    if d < 115. {
                        detonate = true
                    }
                }
                let step = [b.p[0] - prev[0], b.p[1] - prev[1], b.p[2] - prev[2]];
                if hunters
                    .iter()
                    .flatten()
                    .any(|p| takeoff::intercept(prev, step, *p, 72.).is_some())
                {
                    detonate = true
                }
                if ctx.terrain_blocks_path(prev, b.p) == Some(true) {
                    b.p = prev;
                    detonate = true
                }
            }
        }
        if detonate {
            if let Some(h) = b.hit {
                ctx.cancel_world_attack(h)
            }
            if moving {
                drop(core::mem::take(&mut b.model));
                impact(ctx, b, heading);
                *slot = None;
                continue;
            }
            ctx.world_attack_at(b.row, b.p, b.scale, 6., 0.);
            burst_fx(
                ctx,
                if red(ctx) {
                    16
                } else if b.sign > 0 {
                    13
                } else {
                    10
                },
                b.p,
                y,
            );
            crate::sound_bank(ctx).play_monster_at(ctx, 16, b.p);
            *slot = None;
        } else if !b.model.move_to(b.p, heading) {
            b.model = OwnedEffect::emit_from(effects(ctx), route, Anchor::World(b.p, heading));
            if !b.model.active()
                && (moving || b.age <= dt || (b.age / 12.) as u32 != ((b.age - dt) / 12.) as u32)
            {
                fx(ctx, route, b.p, heading)
            }
        }
    }
    with_state(ctx, |s| s.orbs = field);
    for (p, sign, q) in pending {
        current(ctx, p, sign, q);
    }
}

impl Field {
    pub fn destructible(&self) -> bool {
        self.balls
            .iter()
            .flatten()
            .any(|x| matches!(x.kind, Kind::Mine | Kind::Orbit) && !x.broken)
    }
    pub fn strike(&mut self, a: Point, b: Point, r: f32) {
        let d: Point = core::array::from_fn(|j| b[j] - a[j]);
        let len = d.iter().map(|x| x * x).sum::<f32>().max(0.001);
        for ball in self
            .balls
            .iter_mut()
            .flatten()
            .filter(|b| matches!(b.kind, Kind::Mine | Kind::Orbit) && !b.broken)
        {
            let t = ((0..3).map(|j| d[j] * (ball.p[j] - a[j])).sum::<f32>() / len).clamp(0., 1.);
            let q = core::array::from_fn(|j| a[j] + d[j] * t);
            if dist(q, ball.p) <= r + 72. {
                ball.broken = true
            }
        }
    }
}
