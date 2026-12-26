//! Twin Storm. Both owners rendezvous in an ordinary GU wait slot. Only
//! the blue actor owns the warning, world hit serial and shared dome.
use super::*;
use mhgu_sdk::{monster::world::WorldAttack, scene::Scene};
use unit::OwnedEffect;
const CENTER: Point = [600., 0., -700.];
const PATH: &[u8; 801 * 14] = include_bytes!("storm_path.bin");
const START: i32 = 420;
const ON: i32 = START + 172;
// VioletDome grows from 6.5% to 100% over 26 samples. Allow one more
// update for the last submitted particle pose before enabling the full hit.
const DAMAGE: i32 = ON + 30;
const OFF: i32 = START + 348;
const REST: i32 = 801; // includes the last sample (380) of clip 34
const THREATEN_LEN: f32 = 152. * 0.98; // OL Threaten, 2.482667 s at normal speed
const EXHAUST_LEN: f32 = 8. * 60.;

#[inline(never)]
fn summit_pair(in_area: u8, require_detection: bool) -> u8 {
    let Some(Scene::Quest(q)) = Scene::current() else {
        return 0;
    };
    if q.number() != 16000203 || q.map_id().0 != 18 || q.area() != 1 {
        return 0;
    }
    let mut stage = 1;
    let mut recognized = in_area;
    for kind in [port::SPECIES, port::CAL_SPECIES] {
        let Some(mon) = q.displayed_monsters().find(|m| m.kind() == kind) else {
            return 0;
        };
        if mon.area() != 1 {
            return 0;
        }
        recognized &= mon.detected_hunters();
        let (hp, max) = mon.health();
        if hp == 0 || max == 0 || !mon.locally_owned() {
            return 0;
        }
        // Do not start, wait for, or sustain a twin cast while either partner
        // is in a reaction/ailment/trap/mount/death state or has a pending flinch.
        if matches!(mon.current_action().group, 10 | 11 | 13) {
            return 0;
        }
        let pending_flinch = ACTORS.with(|a| {
            a.get(usize::from(mon.local_slot()))
                .and_then(|e| e.as_ref())
                .is_some_and(|e| {
                    e.spawn == mon.spawn()
                        && e.b.flinch > 0
                        && !e.b.storm.as_ref().is_some_and(|c| c.last >= OFF)
                })
        });
        if pending_flinch {
            return 0;
        }
        stage = stage.max(if hp <= max * 3 / 10 {
            3
        } else if hp <= max * 3 / 5 {
            2
        } else {
            1
        });
    }
    if require_detection && recognized == 0 {
        0
    } else {
        stage
    }
}
// Intersect the two GU recognition bitsets with active, same-area hunter
// slots. A target pointer or a displayed map alone is insufficient.
fn gate_stage(ctx: &MonsterContext<'_>, require_detection: bool) -> u8 {
    let mut mask = 0u8;
    for (i, h) in ctx.hunters_in_area().iter().enumerate() {
        if h.is_some_and(|p| p.iter().all(|x| x.is_finite())) {
            mask |= 1 << i;
        }
    }
    if require_detection && mask == 0 {
        return 0;
    }
    summit_pair(mask, require_detection)
}
struct Pair {
    ready: u8,
    done: u8,
    clocks: [f32; 2],
    wait: f32,
    cooldown: f32,
    uses: u8,
    fired: bool,
}
impl Pair {
    const fn new() -> Self {
        Self {
            ready: 0,
            done: 0,
            clocks: [0.; 2],
            wait: 0.,
            cooldown: 0.,
            uses: 0,
            fired: false,
        }
    }
    fn clear(&mut self, cd: f32) {
        self.ready = 0;
        self.done = 0;
        self.clocks = [0.; 2];
        self.wait = 0.;
        self.cooldown = cd;
        self.fired = false;
    }
    fn eligible(&self, stage: u8) -> bool {
        self.cooldown <= 0. && self.uses < 3 && self.uses < stage
    }
}
static PAIR: Shared<Pair> = Shared::new(Pair::new());
pub fn reset() {
    PAIR.with(|s| *s = Pair::new());
}
pub fn request_wait(ctx: &MonsterContext<'_>) -> bool {
    if ctx.character().area() != 1 || !ctx.in_active_area() || ctx.detected_hunters() == 0 {
        return false;
    }
    let stage = gate_stage(ctx, true);
    PAIR.with(|s| s.eligible(stage) && !s.fired)
}
#[derive(Default)]
pub struct Cast {
    origin: Point,
    heading: u16,
    last: i32,
    recovery: Option<f32>,
    exhaust: bool,
    waiting_clip: u16,
    wait_sample: f32,
    waiting: bool,
    hit: Option<u32>,
    horn: OwnedEffect,
    flash: OwnedEffect,
    rays: OwnedEffect,
    lead: OwnedEffect,
    ring: OwnedEffect,
    dome: OwnedEffect,
}
pub fn airborne(c: &Cast) -> bool {
    c.recovery.is_none() && (18..342).contains(&c.last)
}
/// Compact 11-bit phase code for host->guest MRS1 Twin Storm sync:
/// 0 = inactive, 1 = waiting/approach, 2..=802 = perform(t = code - 2),
/// 803..=1600 = rest(n = code - 803).
pub fn sync_state(c: &Cast) -> (u32, bool) {
    let code = if let Some(age) = c.recovery {
        (803 + (age.max(0.) as u32)).min(2047)
    } else if c.last >= 0 {
        (2 + (c.last as u32).min(REST as u32 - 1)).min(802)
    } else {
        1
    };
    (code, c.exhaust)
}
// Walk only while the partner is busy. These are the first two points
// of the baked, mirrored flight, not the later head-slam positions.
fn approach(ctx: &mut MonsterContext<'_>, c: &mut Cast, i: usize, dt: f32) {
    if !c.waiting {
        c.waiting = true;
        return;
    }
    if c.waiting_clip == 4 && c.wait_sample < 94. {
        c.wait_sample += dt;
        if c.wait_sample >= 94. {
            sound_bank(ctx).play_monster(ctx, 2);
        }
        return;
    }
    let [x, y, z] = c.origin;
    let gx = CENTER[0] + if i == 0 { -825. } else { 825. };
    let gz = CENTER[2];
    let to = Bearing::between_xz((x, z), (gx, gz));
    let arrived = to.distance < 1.;
    let goal = if arrived {
        Angle::from_units((i as u16) << 15)
    } else {
        to.yaw
    };
    let yaw = Angle::from_units(c.heading).step_toward(goal, (dt * 1120.) as u16);
    c.heading = yaw.units();
    ctx.set_yaw(yaw);
    let mut walking = false;
    if !arrived && yaw.delta_to(goal).unsigned_abs() < 1400 {
        // Move_Land_Normal (LMT 1) travels 621.2 cm in 74 samples.
        let k = (dt * (621.2 / 74.) / to.distance).min(1.);
        let nx = x + (gx - x) * k;
        let nz = z + (gz - z) * k;
        let floor = ctx
            .character()
            .floor_at([nx, y + 150., nz])
            .filter(|h| h.is_finite())
            .unwrap_or(y);
        if (floor - y).abs() <= 65.
            && ctx.terrain_blocks_path([x, y + 95., z], [nx, floor + 95., nz]) != Some(true)
        {
            c.origin = [nx, floor, nz];
            walking = true;
        }
    }
    ctx.set_simulation_position(c.origin);
    let next = if walking { 1 } else { 0 };
    let length = if walking { 74. } else { 300. };
    if c.waiting_clip != next || c.wait_sample >= length {
        if c.waiting_clip != next {
            c.wait_sample = 0.;
        } else {
            c.wait_sample -= length;
        }
        c.waiting_clip = next;
        ctx.play_clip_blended(next, c.wait_sample as u32, 5.);
        motion_fx::begin(ctx, next);
        with_state(ctx, |s| s.clip = next);
    }
    if walking {
        for sample in [18., 51.] {
            if c.wait_sample < sample && c.wait_sample + dt >= sample {
                sound_bank(ctx).play_monster(ctx, 4);
            }
        }
        motion_fx::advance(ctx, c.wait_sample);
    }
    c.wait_sample += dt;
}

fn stop(ctx: &mut MonsterContext<'_>, mut c: Cast, resume: bool) {
    let aborted = c.recovery.is_none();
    motion_fx::close(ctx);
    ctx.close_attacks();
    if let Some(id) = c.hit.take() {
        ctx.cancel_world_attack(id);
    }
    if (1..342).contains(&c.last) && ctx.character().area() == 1 {
        let mut p = ctx.simulation_position();
        p[1] = projected_floor(ctx, p);
        ctx.set_simulation_position(p);
    }
    with_state(ctx, |s| {
        s.in_air = false;
        s.wait = 0.;
        s.planner.interrupt(true);
        if resume && aborted {
            s.clip = 0;
        }
    });
    ctx.set_motion_speed(1.);
    if resume {
        if aborted && c.last >= 0 {
            ctx.play_clip_blended(0, 0, 6.);
        }
        ctx.restart_motion_sequence();
        ctx.resume_emc_at_state(1);
    }
}

// Latch the release number before takeoff: damage during a cast must not
// change either partner's recovery. Only the third release knocks them down.
fn rest(ctx: &mut MonsterContext<'_>, c: &mut Cast, n: i32, level: u8) {
    if !c.exhaust {
        // One non-looping Threaten, with no roar hitbox or rage transition.
        let sample = n as f32;
        if c.last < REST {
            ctx.close_attacks();
            ctx.play_clip_blended(5, 0, 4.);
            ctx.set_motion_speed(1.);
            with_state(ctx, |s| s.clip = 5);
            motion_fx::threaten(ctx);
        }
        for (tick, cue) in [(2, 25), (9, 18), (111, 0)] {
            if c.last < REST + tick && n >= tick {
                sound_bank(ctx).play_monster(ctx, cue);
            }
        }
        motion_fx::advance(ctx, sample);
        draw(ctx, level, sample >= 3., enraged(ctx));
        c.last = REST + n;
        return;
    }
    let (clip, from, speed) = match n {
        0..100 => (14, 0, 1.3),
        100..370 => (17, 100 + ((n - 100) / 90) * 90, 1.),
        _ => (18, 370, 1.),
    };
    if c.last < REST + from {
        if from == 0 {
            ctx.close_attacks();
            sound_bank(ctx).play_monster(ctx, 13);
        }
        ctx.play_clip_blended(clip, ((n - from) as f32 * speed) as u32, 4.);
        ctx.set_motion_speed(speed);
        with_state(ctx, |s| s.clip = clip);
    }
    c.last = REST + n;
}
pub fn advance_pair(
    ctx: &mut MonsterContext<'_>,
    a: ActionId,
    dt: f32,
    level: u8,
    dead: bool,
    changed: bool,
    flinch: bool,
) -> bool {
    let i = red(ctx) as usize;
    let mut cast = with_state(ctx, |s| s.storm.take()).flatten();
    let idle = a.group == 3 && matches!(a.slot, 128 | 129 | 146 | 147);
    if !ctx.locally_owned() {
        let sync = with_state(ctx, |s| s.guest_storm).flatten();
        if dead || changed || !idle || !ctx.in_active_area() {
            if let Some(c) = cast {
                stop(ctx, c, false);
            }
            return false;
        }
        let Some((code, exhaust)) = sync else {
            if let Some(c) = cast {
                stop(ctx, c, false);
            }
            return false;
        };
        if code < 2 {
            if let Some(c) = cast {
                drop(with_state(ctx, |s| core::mem::replace(&mut s.storm, Some(c))));
            }
            return false;
        }
        let c = cast.get_or_insert_with(|| {
            ctx.close_attacks();
            melee::reset(ctx);
            motion_fx::close(ctx);
            spheres::step(ctx, 0., true);
            Cast {
                exhaust,
                origin: ctx.simulation_position(),
                heading: ctx.yaw(),
                last: -1,
                ..Cast::default()
            }
        });
        c.exhaust = exhaust;
        if code >= 803 {
            let n = (code - 803) as i32;
            if c.recovery.is_none() {
                c.recovery = Some(n as f32);
            }
            rest(ctx, c, n, level);
        } else {
            let target_t = (code - 2) as i32;
            if target_t > c.last {
                if c.last < 0 {
                    motion_fx::close(ctx);
                }
                perform(ctx, c, target_t, i, level);
            }
        }
        drop(with_state(ctx, |s| core::mem::replace(&mut s.storm, cast)));
        return true;
    }
    // These ticks return before refresh_engagement(). Keep the existing
    // recognition alive throughout the walk, flight, discharge and recovery.
    // Calling engage_hunter here would request the entrance cue again.
    if cast.is_some() && !dead && !changed && ctx.locally_owned() && ctx.in_active_area() {
        let seen = ctx.detected_hunters();
        for (slot, hunter) in ctx.hunters_in_area().iter().enumerate() {
            if seen & (1 << slot) != 0 && hunter.is_some() {
                maintain_recognition(ctx, slot as u8);
                // The opener can start before the first normal AI tick.
                with_state(ctx, |s| s.engaged_area = Some(ctx.character().area()));
            }
        }
    }
    let recovering = cast.as_ref().is_some_and(|c| c.last >= OFF);
    let interrupt = dead || (changed && cast.is_some()) || (flinch && !recovering);
    if recovering && idle && !interrupt {
        // Normal stagger damage still counts for breaks and HP but cannot
        // shorten either recovery. Native ailments take priority.
        with_state(ctx, |s| s.flinch = 0);
    }
    if let Some((age, exhaust)) = cast
        .as_ref()
        .and_then(|c| c.recovery.map(|age| (age, c.exhaust)))
    {
        let duration = if exhaust { EXHAUST_LEN } else { THREATEN_LEN };
        if interrupt || !idle || !ctx.locally_owned() || age >= duration {
            let resume = idle && !interrupt && ctx.locally_owned();
            stop(ctx, cast.unwrap(), resume);
            return resume;
        }
        let c = cast.as_mut().unwrap();
        rest(ctx, c, age as i32, level);
        c.recovery = Some(age + dt);
        drop(with_state(ctx, |s| core::mem::replace(&mut s.storm, cast)));
        return true;
    }
    if cast.is_none() && ctx.character().area() != 1 {
        return false;
    }
    // A cart can invalidate the final hunter in between the two actors'
    // ticks. Once released, the field belongs to the active area, not a target.
    let released = cast.as_ref().is_some_and(|c| c.last >= ON);
    let ok = idle
        && !interrupt
        && ctx.in_active_area()
        && ctx.locally_owned()
        && ctx.character().area() == 1
        && (released || target(ctx).is_some());
    let joining = cast.as_ref().is_none_or(|c| c.last < 0);
    let stage = if ok { gate_stage(ctx, joining) } else { 0 };
    let disrupted = dead || changed || (flinch && !recovering) || matches!(a.group, 10 | 11 | 13);
    let t = PAIR.with(|s| {
        if i == 0 {
            s.cooldown = (s.cooldown - dt).max(0.);
        }
        let bit = 1 << i;
        let active = s.ready == 3;
        if !ok
            || (stage == 0 && !recovering)
            || (!active && !s.eligible(stage))
            || s.done & bit != 0
        {
            if (s.ready & bit != 0 && s.done & bit == 0)
                || (disrupted && s.ready != 0 && s.done == 0)
            {
                let cd = if joining && !disrupted && stage != 0 {
                    0.
                } else {
                    300.
                };
                s.clear(cd);
            }
            return -2;
        }
        if cast.is_some() && s.ready & bit == 0 {
            return -2;
        }
        let newly_ready = s.ready & bit == 0;
        s.ready |= bit;
        if newly_ready && s.ready == 3 {
            return -1;
        }
        if s.ready != 3 {
            s.wait += dt;
            if s.wait > 900. {
                s.clear(300.);
                return -2;
            }
            return -1;
        }
        let n = s.clocks[i];
        if n - s.clocks[1 - i] > 8. {
            s.clear(300.);
            return -2;
        }
        s.clocks[i] += dt;
        // Count a release once, not a failed approach or a waiting actor.
        if i == 0 && n >= ON as f32 && !s.fired {
            s.fired = true;
            s.uses += 1;
        }
        if n >= REST as f32 {
            s.done |= bit;
            if s.done == 3 {
                s.clear(0.);
            }
            return REST;
        }
        n as i32
    });
    if t == -2 {
        if let Some(c) = cast {
            let resume = idle && !interrupt && ctx.locally_owned();
            stop(ctx, c, resume);
            return resume;
        }
        return false;
    }
    let c = cast.get_or_insert_with(|| {
        ctx.close_attacks();
        melee::reset(ctx);
        motion_fx::close(ctx);
        spheres::step(ctx, 0., true);
        let waiting_clip = with_state(ctx, |s| {
            let land = s.in_air;
            s.in_air = false;
            s.opening = true;
            s.planner.interrupt(true);
            s.wait = 0.;
            s.clip = if land { 4 } else { 0 };
            s.clip
        })
        .unwrap_or(0);
        ctx.play_clip_blended(waiting_clip, 0, 6.);
        ctx.set_motion_speed(1.);
        Cast {
            waiting_clip,
            exhaust: PAIR.with(|s| s.uses == 2),
            origin: ctx.simulation_position(),
            heading: ctx.yaw(),
            last: -1,
            ..Cast::default()
        }
    });
    if t == -1 {
        approach(ctx, c, i, dt);
    } else if t == REST {
        rest(ctx, c, 0, level);
        c.recovery = Some(dt);
    } else if t >= 0 && t > c.last {
        if c.last < 0 {
            motion_fx::close(ctx);
        }
        perform(ctx, c, t, i, level);
    }
    drop(with_state(ctx, |s| core::mem::replace(&mut s.storm, cast)));
    true
}
fn pose_at(t: i32, i: usize, c: &Cast) -> (Point, u16) {
    let offset = t as usize * 14;
    let sign = if i == 0 { 1. } else { -1. };
    let u = (t as f32 / 84.).min(1.);
    let k = u * u * (3. - 2. * u);
    let dst = core::array::from_fn(|j| {
        let at = offset + 4 * j;
        let q = f32::from_le_bytes(PATH[at..at + 4].try_into().unwrap());
        let target = CENTER[j] + if j == 1 { q } else { sign * q };
        c.origin[j] * (1. - k) + target * k
    });
    let yaw =
        u16::from_le_bytes([PATH[offset + 12], PATH[offset + 13]]).wrapping_add((i as u16) << 15);
    let delta = yaw.wrapping_sub(c.heading) as i16;
    let blend = (t as f32 / 40.).min(1.);
    (
        dst,
        c.heading.wrapping_add((blend * delta as f32) as i16 as u16),
    )
}
fn perform(ctx: &mut MonsterContext<'_>, c: &mut Cast, t: i32, i: usize, level: u8) {
    let prev = c.last;
    let crossed = |n| prev < n && n <= t;
    let (p, yaw) = pose_at(t, i, c);
    ctx.set_simulation_position(p);
    ctx.set_yaw(Angle::from_units(yaw));
    let (clip, from, first, speed) = match t {
        0..84 => (3, 0, 0, 190. / 84.),
        84..234 => (37, 84, 0, 1.),
        234..354 => (50, 234, 0, 1.),
        354..420 => (50, 354, 212, 78. / 66.),
        _ => (34, 420, 0, 1.),
    };
    let sample = first + ((t - from) as f32 * speed) as u32;
    if crossed(from) {
        ctx.play_clip_blended(
            clip,
            if clip == 34 { 0 } else { sample },
            if clip == 34 { 2. } else { 6. },
        );
        ctx.set_motion_speed(speed);
        with_state(ctx, |s| s.clip = clip);
    }
    let (lo, hi) = yaw::WINGS[clip as usize];
    draw(
        ctx,
        level,
        (lo as u32..=hi as u32).contains(&sample),
        enraged(ctx),
    );
    let bank = effects(ctx);
    let emit = |k, p, y| OwnedEffect::emit_from(bank, k, Anchor::World(p, y));
    let head = ctx
        .character()
        .joint_position(10)
        .unwrap_or([p[0], p[1] + 200., p[2]]);
    let tip = cannon::tip(ctx).unwrap_or(head);
    if crossed(20) {
        fx(ctx, 72, p, yaw);
    }
    if crossed(112) {
        c.horn = emit(100 + 2 * i, tip, yaw);
    }
    if (112..342).contains(&t) {
        c.horn.move_to(tip, yaw);
        if t >= 116 && prev / 2 < t / 2 {
            fx(ctx, 99 + 2 * i, tip, 0);
        }
    }
    if crossed(342) {
        c.horn = OwnedEffect::default();
        let q = [tip[0], 5., tip[2]];
        for k in [103, 4, 72] {
            fx(ctx, k, q, yaw);
        }
    }
    for (n, snd) in [
        (0, 3),
        (234, 9),
        (342, 1),
        (START, 24),
        (START + 30, 21),
        (START + 153, 7),
        (START + 155, 22),
        (START + 264, 15),
    ] {
        if crossed(n) {
            sound_bank(ctx).play_monster(ctx, snd);
        }
    }
    if crossed(START + 17) || crossed(START + 81) {
        c.flash = emit(62 + i, head, yaw);
        c.rays = emit(106 + i, head, yaw);
    }
    if crossed(START + 17) {
        c.horn = emit(86 + 4 * i, tip, yaw);
    }
    if (START + 17..ON).contains(&t) {
        c.horn.move_to(tip, yaw);
        c.rays.move_to(head, yaw);
        c.flash.move_to(head, yaw);
        let (sin, cos) = Angle::from_units(yaw).sin_cos();
        let anchor = [p[0] - 100. * sin, p[1] + 200., p[2] - 100. * cos];
        if crossed(START + 101) {
            c.lead = OwnedEffect::emit_masked(bank, 24 - i, Anchor::World(anchor, yaw), 0xfe00);
        }
    }
    if crossed(ON) {
        c.horn = OwnedEffect::default();
        c.flash = OwnedEffect::default();
        c.lead = OwnedEffect::default();
        c.rays = OwnedEffect::default();
    }
    if i == 0 {
        for n in [84, 211, 338, 465] {
            if crossed(n) {
                c.ring = emit(108, CENTER, 0);
            }
        }
        if crossed(ON) {
            c.ring = OwnedEffect::default();
            c.dome = emit(104, CENTER, 0);
            sound_bank(ctx).play_monster_at(ctx, 5, CENTER);
        }
        if crossed(DAMAGE) && c.dome.active() {
            c.hit = ctx.spawn_world_attack(&WorldAttack {
                row: 48,
                yaw: 0,
                position: CENTER,
                scale: 1.,
                delay: 0.,
                elapsed: 0.,
                damage_flags: 0,
            });
        }
        if (ON..OFF).contains(&t) {
            if !c.dome.active() && let Some(id) = c.hit.take() {
                ctx.cancel_world_attack(id);
            }
            if let Some(id) = c.hit {
                ctx.sustain_world_attack(id, CENTER);
            }
            for j in 0..22 {
                if crossed(ON + 19 + j % 7) {
                    let a = j as f32 * core::f32::consts::PI / 11.;
                    fx(
                        ctx,
                        105,
                        [
                            CENTER[0] + 2875. * libm::cosf(a),
                            0.,
                            CENTER[2] + 2875. * libm::sinf(a),
                        ],
                        0,
                    );
                }
            }
        }
        if crossed(OFF) {
            if let Some(id) = c.hit.take() {
                ctx.cancel_world_attack(id);
            }
            c.dome = OwnedEffect::default();
        }
    }
    c.last = t;
}
