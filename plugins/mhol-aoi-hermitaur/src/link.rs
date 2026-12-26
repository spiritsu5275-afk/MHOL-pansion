//! Host/client multiplayer synchronization for em151 crabs (Knight/Swordmaster Ceanataur & Gonngenn Hermitaur).
//! Modeled after Estrellian (`g3_link.rs` + `g3_combat.rs` + `0xa8138` pose convergence):
//! 1. `Replication::Native(&CODEC)` piggybacks persistent combat state, action speed, reaction clip,
//!    buried flag, and Ceanataur wall/ceiling flight anchor onto GU's native action packets (`CB330`/`CC154`).
//! 2. `send_body` / `receive` streams throttled mid-action `(pos, yaw, state)` snapshots over SDK `MRS1`
//!    during scripted movement (`ai::UNDER`, turns, wall/ceiling flight, mid-action tracking) and steady heartbeat.
//! 3. Chained `0xa8138` (`guest_body_pose`) smoothly converges guest pose & yaw using Estrellian's debt model
//!    (harmonizing with native action transitions, `MSP1`, and chained coexistence with Estrellian).
use crate::{ai, aoi_limits, field, is_angry, is_aoi_ex, is_crab, kind, with_state, CLIPS};
use mhgu_sdk::{
    combat::collision::scene_frames,
    monster::{
        ActionId,
        context::MonsterContext,
        network::{self, Words},
    },
};

type Pos = [f32; 3];

const ACTION_TAG: u32 = 0x5100_0000;
const BODY_TAG: u32 = 0x5200_0000;
const SEQ_MASK: u16 = 0x03ff;
const POSE_SYNC_OFFSET: u32 = 0xa8138;

pub(crate) static CODEC: network::Codec = network::Codec {
    pack,
    unpack,
    snapshot: Some(receive),
};

#[derive(Clone, Copy)]
struct BodySample {
    group: u8,
    slot: u8,
    seq: u16,
    pos: Pos,
    yaw: u16,
    driven: bool,
    lifted: bool,
    age: f32,
}

#[derive(Default)]
pub(crate) struct BodyLink {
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
    pub(crate) fn release_guest(&mut self) {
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

fn distance(a: Pos, b: Pos) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    libm::sqrtf(dx * dx + dy * dy + dz * dz)
}

fn approach(from: Pos, to: Pos, step: f32) -> Pos {
    let d = distance(from, to);
    if d <= step || d <= 1e-4 {
        to
    } else {
        let t = step / d;
        [
            from[0] + (to[0] - from[0]) * t,
            from[1] + (to[1] - from[1]) * t,
            from[2] + (to[2] - from[2]) * t,
        ]
    }
}

fn break_stages(k: usize, ex: bool, breaks: [i32; 3]) -> (u32, u32, u32) {
    if k == 2 {
        let (claw, shell, _, _) = aoi_limits(ex);
        (
            ((breaks[0] / claw).clamp(0, 2)) as u32,
            ((breaks[1] / claw).clamp(0, 2)) as u32,
            ((breaks[2] / shell).clamp(0, 2)) as u32,
        )
    } else {
        let shell = [700, 1000][k];
        (
            ((breaks[0] / 410).clamp(0, 1)) as u32,
            ((breaks[1] / 410).clamp(0, 1)) as u32,
            ((breaks[2] / shell).clamp(0, 1)) as u32,
        )
    }
}

fn apply_breaks(k: usize, ex: bool, breaks: &mut [i32; 3], b0: u32, b1: u32, b2: u32) {
    if k == 2 {
        let (claw, shell, _, _) = aoi_limits(ex);
        breaks[0] = breaks[0].max((b0.min(2) as i32) * claw);
        breaks[1] = breaks[1].max((b1.min(2) as i32) * claw);
        breaks[2] = breaks[2].max((b2.min(2) as i32) * shell);
    } else {
        let shell = [700, 1000][k];
        breaks[0] = breaks[0].max((b0.min(1) as i32) * 410);
        breaks[1] = breaks[1].max((b1.min(1) as i32) * 410);
        breaks[2] = breaks[2].max((b2.min(1) as i32) * shell);
    }
}

fn pack_state(k: usize, ex: bool, angry: bool, s: &crate::Brain) -> u32 {
    let (b0, b1, b2) = break_stages(k, ex, s.breaks);
    let shell = (s.ai.shell.clamp(0, 3)) as u32;
    let fury_rem = if angry {
        (s.fury.max(1.) as u32).min(8191)
    } else {
        0
    };
    let lifted = s.flight.is_some_and(|f| f.lifted) as u32;
    let side = s.flight.is_some_and(|f| f.side) as u32;
    (1 << 27)
        | (side << 26)
        | (lifted << 25)
        | (fury_rem << 12)
        | ((angry as u32) << 11)
        | ((s.ai.buried as u32) << 10)
        | ((s.ai.was_angry as u32) << 9)
        | ((s.ai.broken as u32) << 8)
        | (shell << 6)
        | (b2 << 4)
        | (b1 << 2)
        | b0
}

fn apply_state(k: usize, ex: bool, s: &mut crate::Brain, word: u32) {
    if (word & (1 << 27)) == 0 {
        return;
    }
    apply_breaks(k, ex, &mut s.breaks, word & 3, (word >> 2) & 3, (word >> 4) & 3);
    let shell = ((word >> 6) & 3) as i32;
    if k < 2 && shell > 0 {
        s.ai.shell = shell;
    }
    s.ai.broken = (word & (1 << 8)) != 0;
    s.ai.was_angry |= (word & (1 << 9)) != 0;
    s.ai.buried = (word & (1 << 10)) != 0;
    let angry = (word & (1 << 11)) != 0;
    let fury_rem = ((word >> 12) & 8191) as f32;
    s.fury = if angry { fury_rem.max(60.) } else { 0. };
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    if !ctx.locally_owned() {
        return;
    }
    let k = kind(ctx);
    let ex = is_aoi_ex(k);
    let angry = is_angry(ctx);
    let words = with_state(ctx, |s| {
        s.replica.epoch = s.replica.epoch.wrapping_add(1);
        s.replica.sent = 0;
        s.replica.clock = 0.;
        let w0 = ACTION_TAG
            | ((action.slot as u32) << 16)
            | ((s.replica.epoch as u32) << 8)
            | (action.group as u32);
        let (w1, w2) = if action.group == 10 {
            let clip = if s.injury != 0 { s.injury } else { s.react };
            (u32::from(clip), 0u32)
        } else {
            let flags = (s.ai.moving() as u32)
                | ((s.ai.buried as u32) << 1)
                | ((s.flight.is_some() as u32) << 2)
                | ((s.flight.is_some_and(|f| f.side) as u32) << 3)
                | ((s.flight.is_some_and(|f| f.lifted) as u32) << 4);
            let rate_pct = ((s.ai.rate(k, angry) * 100. + 0.5) as u32).clamp(20, 250);
            let fyaw = s.flight.map_or(0u32, |f| u32::from(f.yaw));
            let w2 = s.flight.map_or(0u32, |f| {
                let ay = (f.anchor[1] as i16 as u16) as u32;
                let fy = (f.floor[1] as i16 as u16) as u32;
                ay | (fy << 16)
            });
            (flags | (rate_pct << 8) | (fyaw << 16), w2)
        };
        let w3 = pack_state(k, ex, angry, s);
        [w0, w1, w2, w3]
    });
    if let Some(w) = words {
        *out = w;
    }
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, w: &Words) {
    if ctx.locally_owned() || (w[0] & 0xff00_0000) != ACTION_TAG {
        return;
    }
    let group = w[0] as u8;
    let slot = (w[0] >> 16) as u8;
    if group != action.group || slot != action.slot {
        return;
    }
    let k = kind(ctx);
    let ex = is_aoi_ex(k);
    let pos = ctx.simulation_position();
    let area = ctx.character().area();
    let controller = ctx.network_controller();
    with_state(ctx, |s| {
        if let Some(member) = controller {
            s.replica.bind((member, area));
        }
        s.replica.expected = Some((w[0] >> 8) as u8);
        s.replica.received = None;
        apply_state(k, ex, s, w[3]);
        if group == 10 {
            let clip = (w[1] & 0xffff) as u16;
            s.synced_injury = (clip > 0 && (clip as usize) < CLIPS[k].len()).then_some(clip);
        } else if group == 3 {
            let flags = w[1] & 0xff;
            let rate_pct = (w[1] >> 8) & 0xff;
            let fyaw = (w[1] >> 16) as u16;
            s.synced_moving = (flags & 1) != 0;
            s.ai.buried = (flags & 2) != 0;
            if rate_pct >= 20 {
                s.synced_rate = Some(rate_pct as f32 * 0.01);
            }
            if k < 2 && (flags & 4) != 0 {
                let anchor_y = (w[2] & 0xffff) as i16 as f32;
                let floor_y = (w[2] >> 16) as i16 as f32;
                let side = (flags & 8) != 0;
                let lifted = (flags & 16) != 0;
                s.flight = Some(field::Flight {
                    side,
                    floor: [pos[0], floor_y, pos[2]],
                    anchor: [pos[0], anchor_y, pos[2]],
                    age: 0.,
                    stall: 0.,
                    best_dist: 0.,
                    lifted,
                    yaw: fyaw,
                });
            } else if k < 2 && !matches!(slot, 135 | 136) {
                s.flight = None;
            }
        }
    });
}

fn is_driven(k: usize, action: ActionId, s: &crate::Brain) -> bool {
    if action.group != 3 {
        return false;
    }
    matches!(
        action.slot,
        ai::UNDER | ai::TURN_LEFT | ai::TURN_RIGHT | 135 | 136
    ) || s.ai.moving()
        || s.flight.is_some()
        || ai::action(k, action.slot).is_some_and(|(c, _)| {
            (k == 2 && matches!(c, 40 | 41 | 152 | 153 | 126))
                || (k < 2 && matches!(c, 49 | 50))
        })
}

#[inline(never)]
pub(crate) fn send_body(ctx: &MonsterContext<'_>, action: ActionId, dt: f32) {
    if !ctx.locally_owned()
        || ctx.network_controller().is_none()
        || dt <= 0.
        || !matches!(action.group, 3 | 10)
    {
        return;
    }
    let p = ctx.simulation_position();
    if !p.iter().all(|v| v.is_finite() && v.abs() < 65534.) {
        return;
    }
    let k = kind(ctx);
    let ex = is_aoi_ex(k);
    let angry = is_angry(ctx);
    let words = with_state(ctx, |s| {
        let driven = is_driven(k, action, s);
        let lifted = s.flight.is_some_and(|f| f.lifted);
        let side = s.flight.is_some_and(|f| f.side);
        let buried = s.ai.buried;
        let group10 = action.group == 10;
        let key = ((group10 as u8) << 7)
            ^ ((lifted as u8) << 6)
            ^ ((buried as u8) << 5)
            ^ (action.slot & 0x1f);
        s.replica.clock -= dt;
        if s.replica.sent == key && s.replica.clock > 0. {
            return None;
        }
        s.replica.sent = key;
        s.replica.clock = if driven || lifted { 4. } else { 8. };
        s.replica.seq = s.replica.seq.wrapping_add(1) & SEQ_MASK;
        let [x, y, z] = p.map(|v| (v * 0.5) as i16 as u16 as u32);
        let (b0, b1, b2) = break_stages(k, ex, s.breaks);
        let shell = (s.ai.shell.clamp(0, 3)) as u32;
        let fury_rem = if angry {
            (s.fury.max(1.) as u32).min(8191)
        } else {
            0
        };
        let w0 = BODY_TAG
            | ((action.slot as u32) << 16)
            | ((driven as u32) << 15)
            | ((lifted as u32) << 14)
            | ((angry as u32) << 13)
            | ((buried as u32) << 12)
            | ((group10 as u32) << 11)
            | u32::from(s.replica.seq);
        let w1 = x | (y << 16);
        let w2 = z | (u32::from(ctx.yaw()) << 16);
        let w3 = ((s.replica.epoch as u32) << 24)
            | (b0 << 22)
            | (b1 << 20)
            | (b2 << 18)
            | (shell << 16)
            | ((s.ai.broken as u32) << 15)
            | ((s.ai.was_angry as u32) << 14)
            | ((side as u32) << 13)
            | fury_rem;
        Some([w0, w1, w2, w3])
    })
    .flatten();
    if let Some(w) = words {
        network::send(ctx, &w);
    }
}

#[inline(never)]
extern "C" fn receive(ctx: &MonsterContext<'_>, w: &Words) {
    if ctx.locally_owned() || ctx.health().0 == 0 || (w[0] & 0xff00_0000) != BODY_TAG {
        return;
    }
    let Some(member) = ctx.network_controller() else {
        return;
    };
    let slot = (w[0] >> 16) as u8;
    let group10 = (w[0] & (1 << 11)) != 0;
    let group = if group10 { 10 } else { 3 };
    if ctx.current_action() != ActionId::new(group, slot) {
        return;
    }
    let driven = (w[0] & (1 << 15)) != 0;
    let lifted = (w[0] & (1 << 14)) != 0;
    let angry = (w[0] & (1 << 13)) != 0;
    let buried = (w[0] & (1 << 12)) != 0;
    let seq = (w[0] as u16) & SEQ_MASK;
    let epoch = (w[3] >> 24) as u8;
    let pos = [w[1] as i16, (w[1] >> 16) as i16, w[2] as i16].map(|v| v as f32 * 2.);
    let yaw = (w[2] >> 16) as u16;
    let k = kind(ctx);
    let ex = is_aoi_ex(k);
    let area = ctx.character().area();
    with_state(ctx, |s| {
        s.replica.bind((member, area));
        if s.replica.expected.is_some_and(|id| id != epoch)
            || s.replica.received.is_some_and(|q| {
                !(1..=SEQ_MASK / 2).contains(&(seq.wrapping_sub(q.seq) & SEQ_MASK))
            })
        {
            return;
        }
        apply_breaks(
            k,
            ex,
            &mut s.breaks,
            (w[3] >> 22) & 3,
            (w[3] >> 20) & 3,
            (w[3] >> 18) & 3,
        );
        let shell = ((w[3] >> 16) & 3) as i32;
        if k < 2 && shell > 0 {
            s.ai.shell = shell;
        }
        s.ai.broken = (w[3] & (1 << 15)) != 0;
        s.ai.was_angry |= (w[3] & (1 << 14)) != 0;
        let side = (w[3] & (1 << 13)) != 0;
        s.ai.buried = buried;
        let fury_rem = (w[3] & 0x1fff) as f32;
        s.fury = if angry { fury_rem.max(60.) } else { 0. };
        if k < 2 {
            if lifted {
                if let Some(f) = s.flight.as_mut() {
                    f.lifted = true;
                    f.side = side;
                    f.anchor = [pos[0], pos[1], pos[2]];
                    f.floor[0] = pos[0];
                    f.floor[2] = pos[2];
                } else {
                    s.flight = Some(field::Flight {
                        side,
                        floor: [pos[0], pos[1] - 500., pos[2]],
                        anchor: pos,
                        age: 0.,
                        stall: 0.,
                        best_dist: 0.,
                        lifted: true,
                        yaw,
                    });
                }
            } else if let Some(f) = s.flight.as_mut() {
                f.lifted = false;
            }
        }
        s.replica.received = Some(BodySample {
            group,
            slot,
            seq,
            pos,
            yaw,
            driven,
            lifted,
            age: 0.,
        });
    });
}

// AE220 saves position and heading before A8138; AE230 restores them after rendering.
// Converge guest simulation and evaluated pose smoothly without popping or fighting MSP1.
#[inline(never)]
pub(crate) fn guest_body_pose(ctx: &mut MonsterContext<'_>) {
    let action = ctx.current_action();
    let dt = scene_frames().clamp(0., 3.);
    if ctx.locally_owned()
        || !matches!(action.group, 3 | 10)
        || ctx.health().0 == 0
        || dt <= 0.
    {
        return;
    }
    let Some(controller) = ctx.network_controller() else {
        return;
    };
    let native = ctx.simulation_position();
    if !native.iter().all(|v| v.is_finite()) {
        return;
    }
    let area = ctx.character().area();
    let Some((pos, yaw, lifted)) = with_state(ctx, |s| {
        let l = &mut s.replica;
        l.bind((controller, area));
        let (prev, heading) = l.last.unwrap_or((native, ctx.yaw()));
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
        let mut fast = false;
        let mut lifted = s.flight.is_some_and(|f| f.lifted);
        if let Some(q) = l.received.as_mut() {
            let fresh = q.age == 0.;
            q.age += dt;
            if q.group == action.group && q.slot == action.slot && q.age <= 18. {
                lifted |= q.lifted;
                if q.driven || q.lifted {
                    goal = q.pos;
                    want = q.yaw;
                    fast = true;
                } else if fresh {
                    if distance(native, q.pos) > 35. {
                        for i in [0, 2] {
                            goal[i] = native[i] + 0.5 * (q.pos[i] - native[i]);
                        }
                    }
                    want = q.yaw;
                }
            }
        }
        let limit = if fast { 120. } else { 96. };
        let vlimit = if lifted { 90. } else { 28. };
        let mut p = approach(prev, goal, dt * limit);
        p[1] = goal[1].clamp(prev[1] - vlimit * dt, prev[1] + vlimit * dt);
        l.debt = core::array::from_fn(|i| goal[i] - p[i]);
        let dyaw = want.wrapping_sub(heading) as i16 as i32;
        let max = (dt * 1800.) as i32;
        let step = dyaw.clamp(-max, max);
        let yaw = heading.wrapping_add(step as u16);
        l.yaw_debt = dyaw - step;
        l.last = Some((p, yaw));
        (p, yaw, lifted)
    }) else {
        return;
    };
    if lifted {
        ctx.suppress_terrain_correction();
    }
    unsafe {
        let actor = ctx.actor_address();
        let status = *((actor + 5160) as *const u32);
        if status == 0 {
            return;
        }
        ((status + 64) as *mut Pos).write(pos);
        ((actor + 0x1370) as *mut Pos).write(pos);
        for field in [status + 84, actor + 0x1394, actor + 0xfec] {
            (field as *mut u32).write(u32::from(yaw));
        }
    }
}

#[inline(never)]
pub(crate) fn install_pose_sync() {
    let base = forge::mem::text_addr();
    let header = unsafe { ((base + POSE_SYNC_OFFSET) as *const [u32; 2]).read() };
    // Accept both original GU prologue and already-hooked jump (`0xe51ff004`)
    // so Estrellian and em151_crabs chain cleanly in any load order.
    if header == [0xe92d4830, 0xe1a04000] || header[0] == 0xe51ff004 {
        forge::install_hook!(base, crab_pose_sync);
    }
}

#[forge::hook(offset = 0xa8138)]
unsafe fn crab_pose_sync(actor: u32) -> u32 {
    if let Some(mut ctx) = unsafe { MonsterContext::from_raw(actor) }
        && is_crab(&ctx)
        && !ctx.locally_owned()
    {
        guest_body_pose(&mut ctx);
    }
    original!(actor)
}
