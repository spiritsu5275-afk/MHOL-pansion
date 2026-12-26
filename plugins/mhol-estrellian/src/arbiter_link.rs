// GU routes by boss set/revision/controller. Dynamic em113_03 actors do not
// necessarily have a shared set id. Never transmit addresses or spawn extra AI.
use mhgu_sdk::monster::network::{self, Words};
#[derive(Clone, Copy, Default)]
struct RemotePose {
    ribbon: Ribbon,
    pos: Pos,
    goal: Pos,
    yaw: u16,
    turn_to: u16,
    seq: u16,
    velocity: Pos,
    clip: u16,
    cargo: bool,
    hit: bool,
    age: f32,
}
struct Link {
    send_in: f32,
    seq: u16,
    controller: Option<u8>,
    age: f32,
    mask: u8,
    poses: [Option<RemotePose>; 5],
    area: Option<u8>,
    cursor: usize,
}
impl Link {
    const NEW: Self = Self {
        send_in: 0.,
        seq: 0,
        controller: None,
        age: 999.,
        mask: 0,
        poses: [None; 5],
        area: None,
        cursor: 0,
    };
}
static LINK: Shared<Link> = Shared::new(Link::NEW);
pub(crate) static CODEC: network::Codec = network::Codec {
    pack: pack_flock,
    unpack: unpack_flock,
    snapshot: Some(receive_flock),
};
const TAG: u32 = 0xb5000000;
fn live_flies() -> [Option<(u32, RemotePose)>; 5] {
    let mut out = [None; 5];
    let roster = unsafe { *((forge::mem::text_addr() + SENEMY_PTR_OFFSET) as *const u32) };
    if roster == 0 {
        return out;
    }
    for i in 0..10 {
        let actor = unsafe { *((roster + 28 + i * 4) as *const u32) };
        if actor == 0 {
            continue;
        }
        let Some(c) = (unsafe { MonsterContext::from_raw(actor) }) else {
            continue;
        };
        if c.kind() != port_u02::BUTTERFLY_SPECIES
            || c.health().0 == 0
            || c.current_action().group == 11
            || c.current_action() == ActionId::new(3, ACT_DETONATE)
        {
            continue;
        }
        with_fly(&c, |s| {
            if s.self_terminated || s.death_started {
                return;
            }
            let mut pos = c.simulation_position();
            if let Some(y) = s.altitude {
                pos[1] = y;
            }
            if !pos.iter().all(|v| v.is_finite()) {
                return;
            }
            let clip = if s.pending_hatch || c.current_action() == ActionId::new(3, ACT_HATCH) {
                6
            } else if c.current_action().group == 10 {
                4
            } else if s.clip < 15 {
                s.clip
            } else {
                0
            };
            out[s.mount] = Some((
                actor,
                RemotePose {
                    ribbon: Ribbon::default(),
                    pos,
                    goal: pos,
                    yaw: c.yaw(),
                    turn_to: c.yaw(),
                    seq: 0,
                    velocity: [0.; 3],
                    clip,
                    cargo: s.cargo > 0.,
                    hit: s.raid.is_some_and(|r| r.hit),
                    age: 0.,
                },
            ));
        });
    }
    out
}
fn mask_for(list: &[Option<(u32, RemotePose)>; 5]) -> u8 {
    list.iter()
        .enumerate()
        .fold(0, |m, (i, v)| if v.is_some() { m | 1 << i } else { m })
}
pub(super) fn animation_count(ctx: &MonsterContext<'_>) -> usize {
    if !ctx.locally_owned()
        && let Some(member) = ctx.network_controller()
        && let Some(n) = LINK.with(|l| {
            (l.controller == Some(member) && l.age < 90. && l.area == Some(ctx.character().area()))
                .then(|| l.mask.count_ones() as usize)
        })
    {
        return n;
    }
    alive_count()
}
fn remote_pose(m: usize) -> Option<RemotePose> {
    LINK.with(|l| {
        l.poses
            .get(m)
            .copied()
            .flatten()
            .filter(|p| l.age < 90. && p.age < 90. && l.mask & (1 << m) != 0)
    })
}
fn remote_absent(m: usize) -> bool {
    LINK.with(|l| l.age < 90. && m < 5 && l.mask & (1 << m) == 0)
}
fn head(mask: u8, m: usize, seq: u16) -> u32 {
    TAG | ((mask as u32) << 19) | ((m as u32) << 16) | seq as u32
}
extern "C" fn pack_flock(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    if ctx.locally_owned() {
        *out = [head(mask_for(&live_flies()), 7, LINK.with(|l| l.seq)), 0, 0, 0];
        crate::arbiter::pack_branch(ctx, action, out);
    }
}
extern "C" fn unpack_flock(ctx: &MonsterContext<'_>, action: ActionId, w: &Words) {
    if w[0] & 0xff000000 != TAG {
        return;
    }
    crate::arbiter::unpack_branch(ctx, action, w);
    receive_flock(ctx, w);
}
extern "C" fn receive_flock(ctx: &MonsterContext<'_>, w: &Words) {
    if w[0] & 0xff000000 == crate::arbiter::BODY_TAG {
        crate::arbiter::receive_body(ctx, w);
        return;
    }
    if ctx.locally_owned() || w[0] & 0xff000000 != TAG {
        return;
    }
    let m = ((w[0] >> 16) & 7) as usize;
    let mask = ((w[0] >> 19) & 31) as u8;
    let seq = w[0] as u16;
    let clip = (w[3] & 15) as u16;
    let energy = ((w[3] >> 5) & 127) as u8;
    let stage = ((w[3] >> 12) & 3) as u8;
    if energy > 100 || stage > 2 || clip >= 15 || (m >= 5 && m != 7) || (m < 5 && mask & (1 << m) == 0) {
        return;
    }
    let p = [w[1] as i16 as f32, (w[1] >> 16) as i16 as f32, w[2] as i16 as f32];
    let Some(controller) = ctx.network_controller() else {
        return;
    };
    let accepted = LINK.with(|l| {
        let area = ctx.character().area();
        let mut newest = true;
        if l.area != Some(area) || l.age >= 90. {
            *l = Link::NEW;
            l.area = Some(area);
            l.controller = Some(controller);
        } else if l.controller != Some(controller) {
            // Preserve displayed positions, discard velocity and packet history.
            for p in l.poses.iter_mut().flatten() {
                p.velocity = [0.; 3];
                p.goal = p.pos;
                p.seq = seq.wrapping_sub(1);
                p.hit = false;
            }
            l.controller = Some(controller);
        } else {
            // Poses now travel on different frames. Another mount may have
            // already advanced the shared mask while this pose was in flight.
            if m < 5 && l.poses[m].is_some_and(|q| (seq.wrapping_sub(q.seq) as i16) <= 0) {
                return false;
            }
            if seq.wrapping_sub(l.seq) >= 32768 {
                if m >= 5 || l.seq.wrapping_sub(seq) > 6 || l.mask & (1 << m) == 0 {
                    return false;
                }
                newest = false;
            }
        }
        if newest {
            l.age = 0.;
            l.mask = mask;
            l.seq = seq;
            for i in 0..5 {
                if mask & (1 << i) == 0 {
                    l.poses[i] = None;
                }
            }
        }
        if m < 5 {
            let yaw = (w[2] >> 16) as u16;
            let old = l.poses[m];
            let pos = old.map_or(p, |q| q.pos);
            let velocity = old
                .filter(|q| q.age >= 3. && q.age <= 18. && distance(q.goal, p) < q.age * 70.)
                .map_or([0.; 3], |q| core::array::from_fn(|i| (p[i] - q.goal[i]) / q.age));
            l.poses[m] = Some(RemotePose {
                ribbon: old.map_or(Ribbon::default(), |q| q.ribbon),
                pos,
                goal: p,
                yaw: old.map_or(yaw, |q| q.yaw),
                turn_to: yaw,
                seq,
                velocity,
                clip,
                cargo: w[3] & 16 != 0,
                hit: newest && w[3] & 0x10000 != 0 && matches!(clip, 3 | 7),
                age: 0.,
            });
        }
        newest
    });
    if accepted && w[3] & 0x8000 != 0 {
        crate::arbiter::remote_state(ctx, energy, stage, w[3]);
    }
}

#[inline(never)]
fn advance_flock(ctx: &MonsterContext<'_>, dt: f32) {
    LINK.with(|l| {
        if l.area != Some(ctx.character().area()) || ctx.network_controller().is_none() {
            *l = Link::NEW;
            return;
        }
        if l.controller != ctx.network_controller() {
            for p in l.poses.iter_mut().flatten() {
                p.hit = false;
                p.goal = p.pos;
                p.velocity = [0.; 3];
            }
        }
        l.age += dt;
        for p in l.poses.iter_mut().flatten() {
            p.age += dt;
            if p.age > 12. {
                p.hit = false;
            }
            // At 30 Hz GU advances two 60 Hz scene frames per call. Advance
            // monotonically to the sample over six frames, then coast briefly.
            let left = (6. - (p.age - dt)).max(dt.max(0.001));
            let coast = (p.age - 6.).clamp(0., 3.);
            let goal: Pos = core::array::from_fn(|i| p.goal[i] + p.velocity[i] * coast);
            let step = (distance(p.pos, goal) / left).min(55.) * dt;
            p.pos = flight::approach(p.pos, goal, step);
            let turn = p.turn_to.wrapping_sub(p.yaw) as i16 as f32;
            p.yaw = p
                .yaw
                .wrapping_add(((turn / left).clamp(-2200., 2200.) * dt) as i16 as u16);
        }
    });
}
pub fn tick_link(ctx: &MonsterContext<'_>, dt: f32, energy: u8, stage: u8, angry: bool) {
    if dt <= 0. {
        return;
    }
    if !ctx.locally_owned() {
        advance_flock(ctx, dt);
        return;
    }
    if ctx.network_controller().is_none() {
        return;
    }
    let Some((seq, begin, end)) = LINK.with(|l| {
        l.age = 999.;
        l.send_in -= dt;
        if l.send_in > 0. {
            return None;
        }
        // Distribute five poses over six scene frames instead of a five-packet burst.
        let n = if dt <= 1. {
            1
        } else if dt <= 2. {
            2
        } else {
            3
        };
        let begin = l.cursor;
        let end = (begin + n).min(6);
        l.cursor = end % 6;
        l.send_in += n as f32;
        l.seq = l.seq.wrapping_add(1);
        Some((l.seq, begin, end))
    }) else {
        return;
    };
    let list = live_flies();
    let mask = mask_for(&list);
    let clocks = if angry {
        crate::arbiter::rage_clocks(ctx)
    } else {
        0
    };
    let stats = clocks | 0x8000 | ((energy as u32) << 5) | ((stage as u32) << 12) | ((angry as u32) << 14);
    if mask == 0 {
        if begin == 0 {
            network::send(ctx, &[head(0, 7, seq), 0, 0, stats]);
        }
        return;
    }
    for (i, opt) in list.into_iter().enumerate().take(end).skip(begin) {
        if let Some((_, p)) = opt {
            let [x, y, z] = p.pos.map(|v| v as i16 as u16 as u32);
            network::send(
                ctx,
                &[
                    head(mask, i, seq),
                    x | (y << 16),
                    z | ((p.yaw as u32) << 16),
                    stats | p.clip as u32 | ((p.cargo as u32) << 4) | ((p.hit as u32) << 16),
                ],
            );
        }
    }
}

// P23 groups 5..9 use Bone_fly01..05 plus six wing bones per butterfly.
// Keep their authored wing animation. Translate only these visual joints.
#[inline(never)]
pub fn draw_missing(ctx: &mut MonsterContext<'_>) {
    let mask = LINK.with(|l| if l.age < 90. { l.mask } else { 0 });
    if mask == 0 {
        return;
    }
    let needed = mask & !mask_for(&live_flies());
    for i in 0..5 {
        if needed & (1 << i) == 0 {
            continue;
        }
        let Some(p) = remote_pose(i) else { continue };
        if ctx.in_active_area() && !matches!(p.clip, CLIP_HATCH | CLIP_FLINCH) {
            let mut at = p.pos;
            at[1] += 105.;
            if let Some(anchor) = LINK.with(|l| {
                l.poses[i]
                    .as_mut()?
                    .ribbon
                    .sample(p.clip, scene_frames().clamp(0., 3.), || at)
            }) {
                emit_ribbon(anchor);
            }
        }
        ctx.set_draw_group_visible(port_u02::GROUP_FLYING_BUTTERFLIES + i as u16, true);
        let ch = ctx.character();
        let Some(root) = ch.direct_joint_position(1 + i as u32) else {
            continue;
        };
        let delta = [p.pos[0] - root[0], p.pos[1] + 105. - root[1], p.pos[2] - root[2]];
        if !delta.iter().all(|v| v.is_finite()) {
            continue;
        }
        for j in 0..7 {
            let id = if j == 0 { i + 1 } else { 83 + i * 6 + j };
            if let Some(addr) = ch.direct_joint_matrix_addr(id as u32) {
                let xyz = (addr + 48) as *mut Pos;
                unsafe {
                    let old = xyz.read_unaligned();
                    xyz.write_unaligned(core::array::from_fn(|k| old[k] + delta[k]));
                }
            }
        }
    }
}
