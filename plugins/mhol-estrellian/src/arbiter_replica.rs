// Extra motion for em113_02 only. The ordinary GU action packet owns the
// transition. MRS1 supplies the two distance-driven moves between transitions.
use crate::arbiter_flight::{Pos, approach, distance};
use mhgu_sdk::monster::network::{self, Words};
pub(super) const BODY_TAG: u32 = 0xb600_0000;
// Same-action ordering wraps after 1024 packets. Spend the other six
// bits on sub-frame precision: at full speed a whole frame is ~67 cm.
const SEQ_MASK: u16 = 0x03ff;
const BRANCH_TAG: u32 = 0x2600_0000;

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
struct BodyLink {
    clock: f32,
    sent: u8,
    seq: u16,
    epoch: u8,
    dispatch: Option<DispatchMode>,
    peer: Option<(u8, u8)>,
    expected: Option<u8>,
    received: Option<BodySample>,
    last: Option<(Pos, u16)>,
    debt: Pos,
    yaw_debt: i32,
}
impl BodyLink {
    fn release_guest(&mut self) {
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
            self.dispatch = None;
            self.sent = 0;
        }
    }
}
fn travel_fraction(jump: bool, t: f32) -> f32 {
    let x = if jump { (t - 88.) / 112. } else { (t - 58.) / 40. }.clamp(0., 1.);
    if jump { x * x * (3. - 2. * x) } else { x }
}

fn plan_dispatch(ctx: &MonsterContext<'_>) -> DispatchMode {
    let target = target_pos_and_bearing(ctx);
    let tail = !ctx.tail_detached();
    with_state(ctx, |s| {
        if s.pending_rage_exit {
            return DispatchMode::ExitAngry;
        }
        if s.pending_angry {
            return DispatchMode::MorphAngry;
        }
        if s.pending_hp50_roar {
            return DispatchMode::RoarRefresh;
        }
        if s.ex_mode && s.tactics.ex.chain != 0 {
            return DispatchMode::None;
        }
        if let Some((dest, bearing, dist)) = target
            && s.tactics.wants_turn(bearing, dist, tail)
        {
            let clip = match (bearing.unsigned_abs() > 22000, bearing > 0) {
                (true, true) => CLIP_TURN_L180,
                (true, false) => CLIP_TURN_R180,
                (false, true) => CLIP_TURN_L90,
                (false, false) => CLIP_TURN_R90,
            };
            let p = ctx.character().position();
            let target_yaw = Bearing::between_xz((p[0], p[2]), (dest[0], dest[2])).yaw;
            return DispatchMode::Turn { clip, target_yaw };
        }
        DispatchMode::None
    })
    .unwrap_or(DispatchMode::None)
}
fn select_dispatch(ctx: &MonsterContext<'_>) -> DispatchMode {
    let mode = with_state(ctx, |s| s.replica.dispatch.take())
        .flatten()
        .unwrap_or_else(|| plan_dispatch(ctx));
    with_state(ctx, |s| {
        s.dispatch = mode;
        match mode {
            DispatchMode::MorphAngry => {
                s.pending_angry = false;
                s.pre_rage_stage = s.stage.min(1);
            }
            DispatchMode::RoarRefresh => s.pending_hp50_roar = false,
            DispatchMode::ExitAngry => s.pending_rage_exit = false,
            _ => {}
        }
    });
    mode
}

// Called by the SDK while serializing the action, before the first behavior tick.
// Keep the selected turn and left/right clips identical on both clients.
pub(super) fn pack_branch(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    if action.group != 3 {
        return;
    }
    let mode = (action.slot == 129).then(|| plan_dispatch(ctx));
    with_state(ctx, |s| {
        let l = &mut s.replica;
        l.epoch = l.epoch.wrapping_add(1);
        l.clock = 0.;
        l.dispatch = mode;
        let mut yaw = 0;
        let choice = match action.slot {
            129 => match mode.unwrap_or(DispatchMode::None) {
                DispatchMode::None => 0,
                DispatchMode::MorphAngry => 1,
                DispatchMode::RoarRefresh => 2,
                DispatchMode::ExitAngry => 3,
                DispatchMode::Turn { clip, target_yaw } => {
                    yaw = target_yaw.units();
                    clip
                }
            },
            155 => u16::from(s.ex_mode && s.tactics.ex.empowered),
            145 => s.circle_clip,
            148 => s.side_hop_clip,
            _ => 0,
        };
        out[1] = BRANCH_TAG | ((action.slot as u32) << 16) | ((l.epoch as u32) << 8) | u32::from(choice);
        out[2] = u32::from(yaw);
        if s.ex_mode {
            let ex = &s.tactics.ex;
            out[2] |= ((ex.chain.saturating_sub(162) as u32 & 3) << 16)
                | ((ex.deliveries as u32) << 18)
                | (((ex.hunt_cd / 60. + 0.99) as u32).min(8) << 20)
                | (((ex.cross_cd / 60. + 0.99) as u32).min(18) << 24);
            // Non-turn actions have a spare yaw word.
            if action.slot != 129 {
                out[2] |= (ex.volley_cd as u32).min(1200);
            }
        }
        out[3] = 0x8000 | ((s.angry as u32) << 14) | ((s.stage as u32) << 12) | ((s.energy as u32) << 5);
    });
}
pub(super) fn unpack_branch(ctx: &MonsterContext<'_>, action: ActionId, w: &Words) {
    if ctx.locally_owned() || action.group != 3 || w[1] >> 16 != (BRANCH_TAG >> 16) | u32::from(action.slot) {
        return;
    }
    let Some(member) = ctx.network_controller() else {
        return;
    };
    let choice = w[1] as u8 as u16;
    with_state(ctx, |s| {
        let l = &mut s.replica;
        l.bind((member, ctx.character().area()));
        l.expected = Some((w[1] >> 8) as u8);
        l.received = None;
        l.dispatch = None;
        if s.ex_mode {
            let ex = &mut s.tactics.ex;
            let code = ((w[2] >> 16) & 3) as u8;
            ex.chain = if code == 0 { 0 } else { 162 + code };
            ex.deliveries = (((w[2] >> 18) & 3) as u8).min(2);
            ex.hunt_cd = ((w[2] >> 20) & 15).min(8) as f32 * 60.;
            ex.cross_cd = ((w[2] >> 24) & 31).min(18) as f32 * 60.;
            if action.slot != 129 {
                ex.volley_cd = (w[2] & 0xffff).min(1200) as f32;
            }
        }
        match action.slot {
            155 => {
                s.tactics.ex.empowered = choice == 1;
                s.orbs.empower(choice == 1);
            }
            129 => {
                l.dispatch = match choice {
                    0 => Some(DispatchMode::None),
                    1 => Some(DispatchMode::MorphAngry),
                    2 => Some(DispatchMode::RoarRefresh),
                    3 => Some(DispatchMode::ExitAngry),
                    CLIP_TURN_L90..=CLIP_TURN_R180 => Some(DispatchMode::Turn {
                        clip: choice,
                        target_yaw: Angle::from_units(w[2] as u16),
                    }),
                    _ => None,
                }
            }
            145 if matches!(choice, CLIP_CIRCLE_L | CLIP_CIRCLE_R) => s.circle_clip = choice,
            148 if matches!(
                choice,
                CLIP_SIDE_HOP_L | CLIP_SIDE_HOP_R | CLIP_JUMP_TURN_L | CLIP_JUMP_TURN_R
            ) =>
            {
                s.side_hop_clip = choice
            }
            _ => {}
        }
    });
}

#[inline(never)]
fn send_body(ctx: &MonsterContext<'_>, slot: u8, dt: f32) {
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
            u32::from(s.breaks.tail_cracked)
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
            || l.received
                .is_some_and(|q| !(1..=SEQ_MASK / 2).contains(&(seq.wrapping_sub(q.seq) & SEQ_MASK)))
        {
            return;
        }
        let sample = if matches!(slot, 138 | 139) {
            ((w[0] & 0xfc00) | (w[3] & 1023)) as f32 / 256.
        } else {
            s.breaks.tail_cracked |= w[3] & 1 != 0;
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
        let speed = motion_speed_mult(s.angry, s.alive_flies_cached);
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
        let mut goal: Pos = core::array::from_fn(|i| native[i] + remaining(native[i] - prev[i], l.debt[i]));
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
                        let d = q.travel * (travel_fraction(jump, end) - travel_fraction(jump, q.sample));
                        let (sn, cs) = Angle::from_units(q.yaw).sin_cos();
                        target[0] += sn * d;
                        target[2] += cs * d;
                        // Never extrapolate through a wall while waiting for
                        // the stop packet. An authoritative stop always wins.
                        let raised = |p: Pos| [p[0], p[1] + 115., p[2]];
                        if d > 0. && ctx.terrain_blocks_path(raised(q.pos), raised(target)) == Some(true) {
                            target = if distance(prev, target) < d { prev } else { q.pos };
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
