//! Host/client multiplayer synchronization for em149 Lightenna & Poikilos Lightenna.
//! Follows the Estrellian / em151_crabs architecture:
//! 1. `Replication::Native(&CODEC)` piggybacks persistent state (`horn`, `in_air`, `opening`,
//!    enrage remaining, reaction clip, and Twin Storm phase) onto GU native action packets.
//! 2. `send_body` / `receive` streams throttled mid-action `(pos, yaw, state, storm)` snapshots
//!    over SDK `MRS1` (4 frames / 15 Hz during active steering, flight, or Twin Storm; 8 frames
//!    steady heartbeat otherwise).
//! 3. Chained `0xa8138` (`guest_body_pose`) converges guest pose & yaw smoothly via the residual
//!    debt model while coexisting in any load order with Estrellian and em151_crabs.
use crate::{enraged, port, storm, with_state, yaw};
use mhgu_sdk::{
    combat::collision::scene_frames,
    monster::{
        ActionId,
        context::MonsterContext,
        network::{self, Words},
    },
};

type Pos = [f32; 3];

const ACTION_TAG: u32 = 0x6100_0000;
const BODY_TAG: u32 = 0x6200_0000;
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

fn encode_fury_sec(angry: bool, fury_frames: f32) -> u32 {
    if angry {
        ((fury_frames / 60. + 0.5) as u32).clamp(1, 1023)
    } else {
        0
    }
}

fn pack_state(angry: bool, s: &crate::Brain) -> u32 {
    let (storm_code, storm_exhaust) = s
        .storm
        .as_ref()
        .map(storm::sync_state)
        .unwrap_or((0, false));
    let fury_sec = encode_fury_sec(angry, s.fury);
    (1 << 27)
        | ((angry as u32) << 26)
        | ((s.in_air as u32) << 25)
        | ((s.opening as u32) << 24)
        | ((u32::from(s.horn.min(2))) << 22)
        | ((storm_exhaust as u32) << 21)
        | ((storm_code.min(2047)) << 10)
        | fury_sec
}

fn apply_state(s: &mut crate::Brain, word: u32) {
    if (word & (1 << 27)) == 0 {
        return;
    }
    let angry = (word & (1 << 26)) != 0;
    s.in_air = (word & (1 << 25)) != 0;
    s.opening |= (word & (1 << 24)) != 0;
    let horn = ((word >> 22) & 3).min(2) as u8;
    s.horn = s.horn.max(horn);
    let storm_exhaust = (word & (1 << 21)) != 0;
    let storm_code = ((word >> 10) & 0x7ff) as u16;
    let fury_sec = (word & 0x3ff) as f32;
    s.fury = if angry { (fury_sec * 60.).max(60.) } else { 0. };
    s.guest_storm = if storm_code > 0 {
        Some((storm_code, storm_exhaust))
    } else {
        None
    };
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    if !ctx.locally_owned() {
        return;
    }
    let angry = enraged(ctx);
    let words = with_state(ctx, |s| {
        s.replica.epoch = s.replica.epoch.wrapping_add(1);
        s.replica.sent = 0;
        s.replica.clock = 0.;
        let w0 = ACTION_TAG
            | ((action.slot as u32) << 16)
            | ((s.replica.epoch as u32) << 8)
            | (action.group as u32);
        let w1 = if action.group == 10 {
            let clip = if s.flinch != 0 { s.flinch } else { s.react };
            u32::from(clip)
        } else {
            u32::from(s.clip)
        };
        let w3 = pack_state(angry, s);
        [w0, w1, 0, w3]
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
    let area = ctx.character().area();
    let controller = ctx.network_controller();
    with_state(ctx, |s| {
        if let Some(member) = controller {
            s.replica.bind((member, area));
        }
        s.area = area;
        s.replica.expected = Some((w[0] >> 8) as u8);
        s.replica.received = None;
        apply_state(s, w[3]);
        if group == 10 {
            let clip = (w[1] & 0xffff) as u16;
            s.synced_react = (clip > 0 && (clip as usize) < yaw::YAW.len()).then_some(clip);
        }
    });
}

fn is_driven(action: ActionId, s: &crate::Brain) -> bool {
    if action.group != 3 {
        return false;
    }
    s.storm.is_some()
        || s.in_air
        || matches!(
            s.clip,
            26 | 29 | 31 | 38 | 43 | 48 | 50 | 51 | 52 | 53 | 55 | 86 | 114 | 124 | 129 | 130 | 140
        )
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
    let angry = enraged(ctx);
    let words = with_state(ctx, |s| {
        let driven = is_driven(action, s);
        let lifted = s.in_air || s.storm.as_ref().is_some_and(storm::airborne);
        let group10 = action.group == 10;
        let (storm_code, storm_exhaust) = s
            .storm
            .as_ref()
            .map(storm::sync_state)
            .unwrap_or((0, false));
        let key = ((group10 as u8) << 7)
            ^ ((lifted as u8) << 6)
            ^ (((storm_code > 0) as u8) << 5)
            ^ (action.slot & 0x1f);
        s.replica.clock -= dt;
        if s.replica.sent == key && s.replica.clock > 0. {
            return None;
        }
        s.replica.sent = key;
        s.replica.clock = if driven || lifted { 4. } else { 8. };
        s.replica.seq = s.replica.seq.wrapping_add(1) & SEQ_MASK;
        let [x, y, z] = p.map(|v| (v * 0.5) as i16 as u16 as u32);
        let fury_sec = encode_fury_sec(angry, s.fury);
        let w0 = BODY_TAG
            | ((action.slot as u32) << 16)
            | ((driven as u32) << 15)
            | ((lifted as u32) << 14)
            | ((angry as u32) << 13)
            | ((group10 as u32) << 12)
            | ((s.in_air as u32) << 11)
            | u32::from(s.replica.seq);
        let w1 = x | (y << 16);
        let w2 = z | (u32::from(ctx.yaw()) << 16);
        let w3 = ((s.replica.epoch as u32) << 24)
            | (u32::from(s.horn.min(2)) << 22)
            | ((storm_exhaust as u32) << 21)
            | ((storm_code.min(2047)) << 10)
            | fury_sec;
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
    let group10 = (w[0] & (1 << 12)) != 0;
    let group = if group10 { 10 } else { 3 };
    if ctx.current_action() != ActionId::new(group, slot) {
        return;
    }
    let driven = (w[0] & (1 << 15)) != 0;
    let lifted = (w[0] & (1 << 14)) != 0;
    let angry = (w[0] & (1 << 13)) != 0;
    let in_air = (w[0] & (1 << 11)) != 0;
    let seq = (w[0] as u16) & SEQ_MASK;
    let epoch = (w[3] >> 24) as u8;
    let horn = ((w[3] >> 22) & 3).min(2) as u8;
    let storm_exhaust = (w[3] & (1 << 21)) != 0;
    let storm_code = ((w[3] >> 10) & 0x7ff) as u16;
    let fury_sec = (w[3] & 0x3ff) as f32;
    let pos = [w[1] as i16, (w[1] >> 16) as i16, w[2] as i16].map(|v| v as f32 * 2.);
    let yaw = (w[2] >> 16) as u16;
    let area = ctx.character().area();
    with_state(ctx, |s| {
        s.replica.bind((member, area));
        s.area = area;
        if s.replica.expected.is_some_and(|id| id != epoch)
            || s.replica.received.is_some_and(|q| {
                !(1..=SEQ_MASK / 2).contains(&(seq.wrapping_sub(q.seq) & SEQ_MASK))
            })
        {
            return;
        }
        s.horn = s.horn.max(horn);
        s.in_air = in_air;
        s.fury = if angry { (fury_sec * 60.).max(60.) } else { 0. };
        s.guest_storm = if storm_code > 0 {
            Some((storm_code, storm_exhaust))
        } else {
            None
        };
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
        let mut lifted = s.in_air || s.storm.as_ref().is_some_and(storm::airborne);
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
        let vlimit = if lifted { 110. } else { 28. };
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
    // so Estrellian, em151_crabs, and em149_beetles chain cleanly in any load order.
    if header == [0xe92d4830, 0xe1a04000] || header[0] == 0xe51ff004 {
        forge::install_hook!(base, beetle_pose_sync);
    }
}

#[forge::hook(offset = 0xa8138)]
unsafe fn beetle_pose_sync(actor: u32) -> u32 {
    if let Some(mut ctx) = unsafe { MonsterContext::from_raw(actor) }
        && port::boss(ctx.kind())
        && !ctx.locally_owned()
    {
        guest_body_pose(&mut ctx);
    }
    original!(actor)
}
