//! OL collision streams use local LMT time. Keep contacts live across CAF seams.
use super::*;
use mhgu_sdk::monster::context::AttackChannel;
include!("ol_windows.rs");

#[derive(Default)]
pub struct State {
    track: u16,
    cursor: usize,
    extra: Option<u32>,
}
pub fn reset(ctx: &mut MonsterContext<'_>) {
    if let Some(s) = with_state(ctx, |s| core::mem::take(&mut s.melee)) {
        if s.track != 0 {
            ctx.close_attacks();
        }
        if let Some(h) = s.extra {
            ctx.cancel_world_attack(h);
        }
    }
}
pub fn begin(ctx: &mut MonsterContext<'_>, clip: u16) {
    let track = match (ctx.current_action().slot, clip) {
        (229, 27) => 149,
        (237, 27) => 150,
        _ => clip,
    };
    let carry = with_state(ctx, |s| {
        matches!((s.melee.track, track), (116, 117) | (127, 128))
    }) == Some(true);
    if !carry {
        reset(ctx);
        ctx.close_attacks();
    }
    let rows = windows(red(ctx), track);
    if rows.is_empty() || !ctx.in_active_area() {
        return;
    }
    with_state(ctx, |s| {
        s.melee.track = track;
        s.melee.cursor = if carry {
            rows.iter().take_while(|x| x.0 == 0).count()
        } else {
            0
        };
    });
    advance(ctx, 0.);
}
pub fn advance(ctx: &mut MonsterContext<'_>, sample: f32) {
    if !sample.is_finite() || sample < 0. {
        return;
    }
    let Some((track, first)) = with_state(ctx, |s| (s.melee.track, s.melee.cursor)) else {
        return;
    };
    if track == 0 {
        return;
    }
    let rows = windows(red(ctx), track);
    let mut end = first;
    for &(frame, ch, row) in &rows[first..] {
        if frame as f32 > sample {
            break;
        }
        end += 1;
        if row == u16::MAX {
            if matches!(track, 116 | 127) {
                continue;
            }
            match ch {
                0 => ctx.close_attack_channel(AttackChannel::Primary),
                1 => ctx.close_attack_channel(AttackChannel::Secondary),
                _ => {
                    if let Some(id) = with_state(ctx, |s| s.melee.extra.take()).flatten() {
                        ctx.cancel_world_attack(id)
                    }
                }
            }
        } else {
            match ch {
                0 => ctx.open_attack(row),
                1 => ctx.open_attack_channel(AttackChannel::Secondary, row, 0),
                _ => {
                    let id = ctx.spawn_attached_attack_with_handle(row, 0.);
                    with_state(ctx, |s| s.melee.extra = id);
                }
            }
        }
    }
    if first != end {
        with_state(ctx, |s| s.melee.cursor = end);
    }
}
