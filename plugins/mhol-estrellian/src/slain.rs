//! GU 1.4 CommonLarge slain state. Keep the animation cursor separate
//! from GU's native phase byte, also used by A134C and finish_slain_motion.
use crate::{port, with_state};
use mhgu_sdk::monster::context::MonsterContext;

#[derive(Default)]
pub struct Death {
    started: bool,
    landed: bool,
    finished: bool,
    point_seen: bool,
}

// The SDK exposes neither the corpse collision flags nor the local gather
// handle. Scope all access to the live GU actor during its group 11 callback.
fn corpse_status(ctx: &MonsterContext<'_>, settled: bool) -> i32 {
    unsafe {
        let actor = ctx.actor_address() as *mut u8;
        if settled {
            // A16F0 sets these two bits on transition to a ground corpse.
            // 7E11C and 7E174 test them. Never edit shared DTB data.
            let flags = actor.add(0x1404).cast::<u32>();
            flags.write_unaligned(flags.read_unaligned() | 6);
        }
        let status = actor.add(5160).cast::<*const u8>().read_unaligned();
        status.add(23864).cast::<i32>().read_unaligned()
    }
}

pub fn tick(ctx: &mut MonsterContext<'_>, slot: u8) {
    let sample = ctx.character().motion_sample();
    let point = corpse_status(ctx, false);
    let Some((start, settled, finish, point_seen)) = with_state(ctx, |state| {
        let death = &mut state.death;
        let first = !death.started;
        death.started = true;
        death.point_seen |= point != -1;
        let land = !first && !death.landed && sample >= 390.;
        death.landed |= land;
        let finish = !first && !death.finished && sample >= port::DEATH_END - 1.;
        death.finished |= finish;
        (first, death.landed, finish, death.point_seen)
    }) else {
        return;
    };
    super::timeline(ctx, super::CLIP_DIE, 0, start);
    if start {
        ctx.close_attacks();
        ctx.play_clip_blended(super::CLIP_DIE, 0, 6.);
        ctx.set_motion_speed(1.);
        return;
    }
    if settled {
        corpse_status(ctx, true);
    }
    if !point_seen {
        ctx.finish_slain_motion();
    }
    if finish {
        // The SDK may miss the one-frame end signal, or GU may have already
        // consumed the phase. Only ground slays (81640: slot 0) get this
        // fallback. Never recreate a consumed point or run it on capture.
        if slot == 0 && !point_seen && corpse_status(ctx, false) == -1 {
            unsafe {
                let actor = ctx.actor_address();
                let methods = (actor as *const *const usize).read_unaligned();
                let body_point: unsafe extern "C" fn(u32) =
                    core::mem::transmute(*methods.add(1056 / 4));
                body_point(actor);
            }
        }
        let handle = corpse_status(ctx, false);
        with_state(ctx, |s| s.death.point_seen |= handle != -1);
        forge::log::prelude::error!("estrellian slain slot={} gather={}", slot, handle);
    }
}
