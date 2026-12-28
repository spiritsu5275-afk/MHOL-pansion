use super::*;
include!("g3_tracks.rs");
pub(super) fn clear_contact(ctx: &mut MonsterContext<'_>) {
    if with_state(ctx, |s| s.contact.take()).flatten().is_some() {
        ctx.close_attacks();
    }
}
#[inline(never)]
pub(super) fn combat_contacts(ctx: &mut MonsterContext<'_>, slot: u8) {
    let mut sample = ctx.character().motion_sample();
    let clip = match slot {
        130..=132 => u16::from(slot) - 118,
        133 | 144 => with_state(ctx, |s| s.active_seq_clip).unwrap_or(0),
        134..=139 => u16::from(slot) - 117,
        143 if with_state(ctx, |s| !s.walking) == Some(true) => CLIP_RUN,
        149 => CLIP_BACK_BITE,
        _ => 0,
    };
    let track = match clip {
        CLIP_DASH_START | CLIP_DASH_LOOP => {
            if clip == CLIP_DASH_LOOP {
                sample += 20.;
            }
            CLIP_DASH_LOOP
        }
        _ => clip,
    };
    if ctx.entering_action() || !sample.is_finite() {
        clear_contact(ctx);
        return;
    }
    tick_contact(ctx, track, sample)
}
#[inline(never)]
fn tick_contact(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32) {
    use mhgu_sdk::{combat::collision::Contact, monster::context::AttackChannel};
    let detached = ctx.tail_detached();
    let current = contacts(clip)
        .iter()
        .find(|&&(a, b, _, _, cut)| sample >= a && sample < b && (!detached || cut != 255));
    let key = current.map(|_| (clip, clip == CLIP_BACK_BITE && sample >= 118.5));
    let prev = with_state(ctx, |s| core::mem::replace(&mut s.contact, key)).flatten();
    if prev != key && prev.is_some() {
        ctx.close_attacks();
    }
    let Some(&(_, _, row, full, cut)) = current else {
        return;
    };
    if key != prev {
        ctx.open_attack(row);
    }
    // Same embedded primary contact as MonsterContext::live_attack_channel
    // (GU 1.4). Only borrow it for this actor's game-thread callback.
    let status = unsafe { *((ctx.actor_address() + 5160) as *const u32) };
    if status == 0 {
        return;
    }
    let Some(hit) = (unsafe { Contact::from_raw(status + 2456) }) else {
        return;
    };
    if !hit.enabled() || hit.owner_address() != ctx.actor_address() {
        return;
    }
    let idx = if detached { cut } else { full };
    if let Some(group) = hit.shape_groups().and_then(|r| r.get(idx)) {
        hit.set_shape_group(group);
    } else {
        clear_contact(ctx);
        return;
    }
    ctx.extend_attack_channel(AttackChannel::Primary, 6.);
}
use crate::arbiter_flight::{Pos, approach, distance};
use mhgu_sdk::monster::network::{self, Words};
pub(super) const BODY_TAG: u32 = 0x4700_0000;
// Same-action ordering wraps after 1024 packets. Spend the other six
// bits on sub-frame precision: at full speed a whole frame is ~67 cm.
const SEQ_MASK: u16 = 0x03ff;

#[derive(Clone, Copy)]
struct BodySample {
    slot: u8,
    seq: u16,
    pos: Pos,
    yaw: u16,
    sample: f32,
    travel: f32,
    moving: bool,
    blocked: bool,
    age: f32,
    progress: f32,
}
#[derive(Default)]
pub(super) struct BodyLink {
    clock: f32,
    sent: u8,
    seq: u16,
    epoch: u8,

    peer: Option<(u8, u8)>,
    expected: Option<u8>,
    received: Option<BodySample>,
    last: Option<(Pos, u16)>,
    debt: Pos,
    yaw_debt: i32,
}
impl BodyLink {
    pub(super) fn release_guest(&mut self) {
        self.peer = None;
        self.received = None;
        self.last = None;
        self.expected = None;
        self.debt = [0.; 3];
        self.yaw_debt = 0;
    }
    fn bind(&mut self, key: (u8, u8)) {
        if self.peer != Some(key) {
            let last = self
                .last
                .filter(|_| self.peer.is_some_and(|(_, area)| area == key.1));
            self.release_guest();
            self.peer = Some(key);
            self.last = last;

            self.sent = 0;
        }
    }
}
// Preserve the untrimmed RushThumpF root velocity profile at reduced range.
fn travel_fraction(jump: bool, t: f32) -> f32 {
    if jump {
        let x = ((t - 88.) / 112.).clamp(0., 1.);
        return x * x * (3. - 2. * x);
    }
    let f = t.clamp(40., 123.);
    if f < 60. {
        (f - 40.) * 10793. / 20. / 65535.
    } else if f < 71. {
        (10793. + (f - 60.) * 1096.5) / 65535.
    } else if f < 92. {
        (22854.5 + (f - 71.) * (52472. - 22854.5) / 21.) / 65535.
    } else {
        (52472. + (f - 92.) * (65535. - 52472.) / 31.) / 65535.
    }
}
#[derive(Default)]
pub(super) struct Pursuit {
    last: f32,
    travel: f32,
    direction: u16,
    blocked: bool,
    locked: bool,
}

// GU adaptation of JumpPressure_Normal and RushThumpF. Their XZ LMT
// tracks are neutral. Aim during startup, then commit to limited travel.
// Always integrate differences of animation time, including marker skips.
#[inline(never)]
pub(super) fn pursuit(ctx: &mut MonsterContext<'_>, jump: bool) {
    if !ctx.locally_owned() {
        // Keep a passive plan so GU can transfer AI ownership mid-lunge
        // without locking onto a different hunter and restarting the travel.
        with_state(ctx, |s| {
            let slot = if jump { 139 } else { 138 };
            if let Some(q) = s
                .replica
                .received
                .filter(|q| q.slot == slot && q.age <= 16.)
            {
                s.pursuit = Pursuit {
                    last: q.progress,
                    direction: q.yaw,
                    travel: q.travel,
                    locked: q.moving,
                    blocked: q.blocked,
                };
            } else if ctx.entering_action() {
                s.pursuit = Default::default();
            }
        });
        return;
    }
    if ctx.entering_action() {
        with_state(ctx, |s| s.pursuit = Default::default());
        return;
    }
    let sample = ctx.character().motion_sample();
    if !sample.is_finite() || sample < 0. {
        return;
    }
    let (start, end) = if jump { (88., 200.) } else { (40., 123.) };
    let Some(mut plan) = with_state(ctx, |s| core::mem::take(&mut s.pursuit)) else {
        return;
    };
    if sample > plan.last && plan.last < end && !plan.blocked {
        if plan.last < start || (!jump && sample < 66.) {
            let target = target(ctx);
            if let Some((_, bearing, d)) = target {
                // RushThumpF tracks an entity for the launch, up to 70 deg/s.
                let limit = if plan.last < start {
                    if !jump && sample < 24. { 1800. } else { 550. }
                } else {
                    127.
                };
                let max = (limit * scene_frames().clamp(0., 3.)) as i32;
                if plan.last < start || (d > 350. && bearing.unsigned_abs() < 12743) {
                    let next =
                        Angle::from_units(ctx.yaw()).offset(i32::from(bearing).clamp(-max, max));
                    ctx.set_yaw(next);
                    plan.direction = next.units();
                }
                if !plan.locked && sample >= start {
                    plan.locked = true;
                    plan.travel = if jump {
                        (d - 85.).clamp(0., 540.)
                    } else {
                        (d + 385.).clamp(840., 2700.)
                    };
                }
            } else if sample >= start {
                plan.blocked = true;
            }
        }
        if plan.locked && sample > start {
            let fraction = |t| travel_fraction(jump, t);
            let step = plan.travel * (fraction(sample) - fraction(plan.last));
            let from = ctx.simulation_position();
            let (sn, cs) = Angle::from_units(plan.direction).sin_cos();
            let to = [from[0] + sn * step, from[1], from[2] + cs * step];
            let raised = |v: [f32; 3]| [v[0], v[1] + 115., v[2]];
            let floor = ctx.character().floor_at([to[0], from[1] + 230., to[2]]);
            if ctx.terrain_blocks_path(raised(from), raised(to)) == Some(true)
                || floor.is_some_and(|h| !h.is_finite() || (h - from[1]).abs() > 210.)
            {
                plan.blocked = true;
            } else {
                ctx.set_simulation_position(to);
            }
        }
        plan.last = sample;
    }
    with_state(ctx, |s| s.pursuit = plan);
}
#[inline(never)]
pub(super) fn send_body(ctx: &MonsterContext<'_>, slot: u8, dt: f32) {
    let p = ctx.simulation_position();
    if dt <= 0. || !p.iter().all(|v| v.is_finite() && v.abs() < 65534.) {
        return;
    }
    let words = with_state(ctx, |s| {
        let l = &mut s.replica;
        l.clock -= dt;
        let driven = matches!(slot, 138 | 139);
        let travel = &s.pursuit;
        let moving = driven && travel.locked && !travel.blocked;
        let blocked = driven && travel.blocked;
        let key = if moving {
            slot - 128
        } else if blocked {
            slot - 64
        } else {
            slot
        };
        if l.sent == key && l.clock > 0. {
            return None;
        }
        l.sent = key;
        l.clock = if driven { 4. } else { 8. };
        l.seq = l.seq.wrapping_add(1) & SEQ_MASK;
        let [x, y, z] = p.map(|v| (v * 0.5) as i16 as u16 as u32);
        let sample = if driven {
            (travel.last * 256. + 0.5) as u16 as u32
        } else {
            // Non-pursuit slots have no animation sample. Replicate only
            // the cosmetic first tail stage here, never cut or award a part.
            u32::from(s.missing & 16 != 0)
        };
        let distance = if moving { travel.travel } else { 0. };
        Some([
            BODY_TAG | ((slot as u32) << 16) | (sample & 0xfc00) | l.seq as u32,
            x | (y << 16),
            z | ((ctx.yaw() as u32) << 16),
            ((l.epoch as u32) << 24)
                | ((blocked as u32) << 23)
                | ((moving as u32) << 22)
                | ((distance as u32) << 10)
                | (sample & 1023),
        ])
    })
    .flatten();
    if let Some(w) = words {
        network::send(ctx, &w);
    }
}
#[inline(never)]
pub(super) fn receive_body(ctx: &MonsterContext<'_>, w: &Words) {
    let slot = (w[0] >> 16) as u8;
    if ctx.locally_owned()
        || ctx.health().0 == 0
        || !(128..=165).contains(&slot)
        || ctx.current_action() != ActionId::new(3, slot)
    {
        return;
    }
    let Some(member) = ctx.network_controller() else {
        return;
    };
    let epoch = (w[3] >> 24) as u8;
    let seq = w[0] as u16 & SEQ_MASK;
    let travel = ((w[3] >> 10) & 4095) as f32;
    let moving = w[3] & (1 << 22) != 0;
    let blocked = w[3] & (1 << 23) != 0;
    if blocked && (moving || !matches!(slot, 138 | 139)) {
        return;
    }
    if travel > 2700. || (slot == 139 && travel > 540.) || (moving && !matches!(slot, 138 | 139)) {
        return;
    }
    let pos = [w[1] as i16, (w[1] >> 16) as i16, w[2] as i16].map(|v| v as f32 * 2.);
    with_state(ctx, |s| {
        let l = &mut s.replica;
        l.bind((member, ctx.character().area()));
        if l.expected.is_some_and(|id| id != epoch)
            || l.received.is_some_and(|q| {
                !(1..=SEQ_MASK / 2).contains(&(seq.wrapping_sub(q.seq) & SEQ_MASK))
            })
        {
            return;
        }
        let sample = if matches!(slot, 138 | 139) {
            ((w[0] & 0xfc00) | (w[3] & 1023)) as f32 / 256.
        } else {
            s.missing |= ((w[3] & 1) << 4) as u8;
            0.
        };
        // A late but newer sample may trail the extrapolated frame. Do not
        // replay that part of the approach. A stop bypasses prediction.
        let progress = l
            .received
            .filter(|q| moving && q.moving && q.slot == slot)
            .map_or(sample, |q| q.progress.max(sample));
        l.received = Some(BodySample {
            slot,
            seq,
            pos,
            yaw: (w[2] >> 16) as u16,
            sample,
            travel,
            moving,
            blocked,
            age: 0.,
            progress,
        });
    });
}

// AE220 saves the position and heading before A8138. AE230 restores these
// saved values after rendering. Keep the simulation and the evaluated pose
// together, including when a native action packet or MSP1 corrected the root.
#[inline(never)]
pub(super) fn guest_body_pose(ctx: &MonsterContext<'_>) {
    let action = ctx.current_action();
    let dt = scene_frames().clamp(0., 3.);
    if ctx.locally_owned() || action.group != 3 || ctx.health().0 == 0 || dt <= 0. {
        return;
    }
    let Some(controller) = ctx.network_controller() else {
        return;
    };
    let native = ctx.simulation_position();
    if !native.iter().all(|v| v.is_finite()) {
        return;
    }
    let Some((pos, yaw)) = with_state(ctx, |s| {
        let speed = stage_speed(s.stage, s.rage_active);
        let l = &mut s.replica;
        l.bind((controller, ctx.character().area()));
        let (prev, heading) = l.last.unwrap_or((native, ctx.yaw()));
        // MSP1 can write the same correction on consecutive frames. Consume
        // overlapping steps instead of adding the full correction each time.
        let remaining = |delta: f32, debt: f32| {
            if delta * debt > 0. {
                debt - delta.clamp(debt.min(0.), debt.max(0.))
            } else {
                debt
            }
        };
        let mut goal: Pos =
            core::array::from_fn(|i| native[i] + remaining(native[i] - prev[i], l.debt[i]));
        let turn = ctx.yaw().wrapping_sub(heading) as i16;
        let mut want = ctx
            .yaw()
            .wrapping_add(remaining(turn as f32, l.yaw_debt as f32) as i16 as u16);
        if let Some(q) = l.received.as_mut() {
            let fresh = q.age == 0.;
            q.age += dt;
            if q.slot == action.slot && q.age <= 16. {
                if matches!(q.slot, 138 | 139) {
                    // Both clips have zero horizontal root motion. Use the last
                    // accepted host position and only the unplayed fraction.
                    let mut target = q.pos;
                    if q.moving {
                        let jump = q.slot == 139;
                        q.progress = q.progress.max(q.sample + q.age.min(8.) * speed);
                        let end = q.progress;
                        let d = q.travel
                            * (travel_fraction(jump, end) - travel_fraction(jump, q.sample));
                        let (sn, cs) = Angle::from_units(q.yaw).sin_cos();
                        target[0] += sn * d;
                        target[2] += cs * d;
                        // Never extrapolate through a wall while waiting for
                        // the stop packet. An authoritative stop always wins.
                        let raised = |p: Pos| [p[0], p[1] + 115., p[2]];
                        if d > 0.
                            && ctx.terrain_blocks_path(raised(q.pos), raised(target)) == Some(true)
                        {
                            target = if distance(prev, target) < d {
                                prev
                            } else {
                                q.pos
                            };
                        }
                    }
                    goal[0] = target[0];
                    goal[2] = target[2];
                    want = q.yaw;
                } else if fresh {
                    // Other clips already move through their LMT tracks. Correct
                    // drift once per sample without applying that motion twice.
                    if distance(native, q.pos) > 45. {
                        for i in [0, 2] {
                            goal[i] = native[i] + 0.5 * (q.pos[i] - native[i]);
                        }
                    }
                    want = q.yaw;
                }
            }
        }
        let limit = match action.slot {
            138 => 96.,
            139 => 28.,
            143 | 145 | 148 => 88.,
            131..=137 | 144 | 149 | 151..=154 => 112.,
            _ => 48.,
        };
        let mut p = approach(prev, goal, dt * limit);
        p[1] = goal[1].clamp(prev[1] - 28. * dt, prev[1] + 28. * dt);
        l.debt = core::array::from_fn(|i| goal[i] - p[i]);
        let dyaw = want.wrapping_sub(heading) as i16 as i32;
        let max = (dt * 1800.) as i32;
        let step = dyaw.clamp(-max, max);
        let yaw = heading.wrapping_add(step as u16);
        l.yaw_debt = dyaw - step;
        l.last = Some((p, yaw));
        (p, yaw)
    }) else {
        return;
    };
    unsafe {
        let actor = ctx.actor_address();
        let status = *((actor + 5160) as *const u32);
        if status == 0 {
            return;
        }
        ((status + 64) as *mut Pos).write(pos);
        ((actor + 0x1370) as *mut Pos).write(pos);
        for field in [status + 84, actor + 0x1394, actor + 0xfec] {
            (field as *mut u32).write(yaw as u32);
        }
    }
}

pub(super) fn transition(ctx: &MonsterContext<'_>, received: Option<u8>) -> u8 {
    with_state(ctx, |s| {
        let l = &mut s.replica;
        if let Some(epoch) = received {
            if let Some(id) = ctx.network_controller() {
                l.bind((id, ctx.character().area()));
            }
            l.expected = Some(epoch);
            l.received = None;
        } else {
            l.epoch = l.epoch.wrapping_add(1);
            l.sent = 0;
        }
        l.epoch
    })
    .unwrap_or(0)
}
