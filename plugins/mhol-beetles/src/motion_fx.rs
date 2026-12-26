//! Non-damaging OL sequence events. Time advances on the active animation,
//! independently of the local owner's AI and combat marker callbacks.
use super::*;
use alloc::vec::Vec;
use unit::OwnedEffect;

const DATA: &[u8] = include_bytes!("motion_fx.bin");
const TRACKS: usize = 154;
const HEADER: usize = TRACKS * 2 * 4;
fn word(at: usize) -> u16 {
    u16::from_le_bytes([DATA[at], DATA[at + 1]])
}

#[derive(Default)]
pub struct Track {
    clip: u16,
    next: usize,
    end: usize,
    held: Vec<(usize, OwnedEffect)>,
}

pub fn close(ctx: &MonsterContext<'_>) {
    drop(with_state(ctx, |s| core::mem::take(&mut s.motion_fx)));
}

fn pose(ctx: &MonsterContext<'_>, at: usize) -> Option<(Point, [u16; 3])> {
    if matches!(word(at+2),86|90) {
        return cannon::tip(ctx).map(|p| (p,[0,ctx.yaw(),0]));
    }
    let joint = DATA[at + 4];
    let ground = DATA[at + 5] == 1;
    let off: Point = core::array::from_fn(|j| word(at + 6 + j * 2) as i16 as f32);
    let yaw = ctx.yaw();
    let (sin, cos) = Angle::from_units(yaw).sin_cos();
    let mut p = if joint == 0 {
        let [x, y, z] = ctx.character().position();
        [
            x + off[0] * cos + off[2] * sin,
            y + off[1],
            z + off[2] * cos - off[0] * sin,
        ]
    } else {
        let id = u16::from(joint - 1);
        let root = ctx.character().joint_position(id)?;
        if off == [0.; 3] {
            root
        } else if let Some(m) = ctx.character().joint_transform(id) {
            core::array::from_fn(|j| {
                m[12 + j] + m[j] * off[0] + m[4 + j] * off[1] + m[8 + j] * off[2]
            })
        } else {
            [
                root[0] + off[0] * cos + off[2] * sin,
                root[1] + off[1],
                root[2] + off[2] * cos - off[0] * sin,
            ]
        }
    };
    if ground {
        p[1] = ctx
            .character()
            .floor_at([p[0], p[1] + 240., p[2]])
            .filter(|v| v.is_finite())
            .unwrap_or_else(|| ctx.ground_height());
    }
    Some((
        p,
        [
            word(at + 12),
            yaw.wrapping_add(word(at + 14)),
            word(at + 16),
        ],
    ))
}

pub fn begin(ctx: &MonsterContext<'_>, clip: u16) {
    let a = ctx.current_action();
    let track = match (a.group, a.slot, clip) {
        (3, 161, 33) if !red(ctx) => 146,
        (10, 96..=102, 10) => 147,
        (3, 241, 64) if red(ctx) => 148,
        (3, 229, 27) => 149,
        (3, 237, 27) if !red(ctx) => 150,
        (3, 248, 78) => 151,
        (3, 128, 5) => 152,
        (3, 184, 56) if red(ctx) => 153,
        _ => clip,
    };
    begin_track(ctx, clip, track);
}

pub fn threaten(ctx: &MonsterContext<'_>) {
    // Even when the storm owns slot 128, use Threaten rather than FindPlayer.
    begin_track(ctx, 5, 5);
}

fn begin_track(ctx: &MonsterContext<'_>, clip: u16, track: u16) {
    let h = 4 * (red(ctx) as usize * TRACKS + track as usize);
    let next = HEADER + 18 * word(h) as usize;
    let end = next + 18 * word(h + 2) as usize;
    drop(with_state(ctx, |s| {
        let mut next_track=Track { clip,next,end,held:Vec::new() };
        if matches!(clip,27|28|87|88|115|116|141|142) {
            let items=&mut s.motion_fx.held;
            if let Some(i)=items.iter().position(|(at,_)| matches!(word(*at+2),86|90)) {
                next_track.held.push(items.swap_remove(i));
            }
        }
        core::mem::replace(&mut s.motion_fx,next_track)
    }));
    advance(ctx, 0.);
}

pub fn advance(ctx: &MonsterContext<'_>, sample: f32) {
    if !sample.is_finite() || sample < 0. {
        return;
    }
    let Some(mut track) = with_state(ctx, |s| {
        let t = &mut s.motion_fx;
        let due = t.next < t.end && word(t.next) as f32 <= sample;
        (due || !t.held.is_empty()).then(|| core::mem::take(t))
    })
    .flatten() else {
        return;
    };
    let visible = ctx.in_active_area();
    let expired = match track.clip {
        28 => sample>=58.,
        32|134 => sample>=180.,
        42 => sample>=118.,
        _ => false,
    };
    if visible {
        if expired {track.held.retain(|(at,_)|!matches!(word(*at+2),86|90));}
        track
            .held
            .retain(|(at, fx)| pose(ctx, *at).is_some_and(|(p, rot)| fx.pose(p, rot)));
    } else {
        track.held.clear();
    }
    while track.next < track.end && word(track.next) as f32 <= sample {
        let at = track.next;
        track.next += 18;
        if !visible {
            continue;
        }
        if matches!(word(at+2),86|90) && (expired || track.held.iter().any(|(a,_)| matches!(word(*a+2),86|90))) {continue;}
        let Some((p, rot)) = pose(ctx, at) else {
            continue;
        };
        let route = word(at + 2) as usize;
        let anchor = Anchor::RotatedWorld(p, rot);
        if DATA[at + 5] == 2 {
            let effect = OwnedEffect::emit_from(effects(ctx), route, anchor);
            if effect.active() {
                track.held.push((at, effect));
                continue;
            }
        }
        unsafe { effects(ctx).emit(route, Anchor::RotatedWorld(p, rot)) };
    }
    drop(with_state(ctx, |s| {
        core::mem::replace(&mut s.motion_fx, track)
    }));
}
