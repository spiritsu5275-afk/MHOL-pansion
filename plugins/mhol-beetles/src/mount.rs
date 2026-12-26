// GU 1.4. GU owns the rider (C6E14/C6BE4), input, meter and outcomes.
// Supply the missing monster side only. No player writes or global detours.
#[derive(Clone, Copy, Default)]
struct Ride {
    action: Option<ActionId>,
    age: f32,
    segment: usize,
    elapsed: f32,
    released: bool,
}

fn ride_action(a: ActionId) -> bool {
    (a.group == 10 && (154..=166).contains(&a.slot)) || a == ActionId::new(13, 0)
}

fn ride_flags(ctx: &MonsterContext<'_>, ready: bool, offer: bool) {
    let actor = ctx.actor_address();
    unsafe {
        // 2F748C tests readiness, 992BC tests the initial latch window.
        *((actor + 0x7586) as *mut u8) = ready as u8;
        *((actor + 0x7587) as *mut u8) = offer as u8;
    }
}

fn release_ride(ctx: &MonsterContext<'_>) {
    ride_flags(ctx, false, false);
    let actor = ctx.actor_address();
    unsafe {
        *((actor + 0x758c) as *mut f32) = 0.;
        *((actor + 0x75a4) as *mut f32) = 85.;
    }
}

fn clear_ride(ctx: &MonsterContext<'_>) {
    let active = with_state(ctx, |s| s.ride.action.take().is_some()).unwrap_or(false);
    if active {
        release_ride(ctx);
    }
}

#[inline(never)]
fn tick_ride(ctx: &mut MonsterContext<'_>, action: ActionId, dt: f32, _stage: u8) {
    ctx.close_attacks();
    let Some(mut r) = with_state(ctx, |s| s.ride) else {
        return;
    };
    let actor = ctx.actor_address();
    let offer = action.group == 10 && action.slot < 161;
    let latch = action.group == 10 && !offer;
    let entry = ctx.entering_action() || r.action != Some(action);
    if entry {
        r = Ride {
            action: Some(action),
            ..Ride::default()
        };
        with_state(ctx, |s| {
            s.in_air = false;
            s.planner.interrupt(true);
        });
    }
    if r.released {
        return;
    }
    r.age += dt;
    r.elapsed += dt;
    // GU initializes the timer on 10/161..166 (75BEC). Table 13 is what
    // 97DDC checks for the native win and escape reactions, even across macros.
    let remaining = unsafe { *((actor + 0x758c) as *const f32) };
    let expired = if offer {
        r.age >= 150.
    } else {
        r.age >= 1200. || (!entry && !(remaining > 0.) && r.age >= 12.)
    };
    if expired && ctx.locally_owned() {
        release_ride(ctx);
        r.released = true;
        with_state(ctx, |s| s.ride = r);
        ctx.resume_emc_at_state(EMC_COMBAT_STATE);
        return;
    }
    ride_flags(ctx, true, offer);
    unsafe {
        *((actor + 0x75a4) as *mut f32) = 85.;
    }

    if latch && r.age >= 38. && remaining > 0. && ctx.locally_owned() {
        let reset: unsafe extern "C" fn(u32, u32) =
            unsafe { core::mem::transmute(forge::mem::text_addr() + 0x8282c) };
        unsafe {
            reset(actor, 0);
        }
        r.released = true;
        with_state(ctx, |s| s.ride = r);
        if ctx.emc_table() == 13 {
            ctx.schedule_emc();
        } else {
            release_ride(ctx);
            ctx.resume_emc_at_state(EMC_COMBAT_STATE);
        }
        return;
    }
    // LMT samples at 60 Hz. The gauge reads these same clips through
    // B1A2C. No combat events, damage channels or movement are replayed.
    const REST: u16 = 0;
    let cycle: &[(u16, f32)] = if offer {
        &[(7, 62.), (REST, 141.)]
    } else if latch {
        &[(REST, 141.)]
    } else {
        &[
            (REST, 112.),
            (15, 110.),
            (16, 110.),
            (REST, 104.),
            (5, 141.),
        ]
    };
    let sample = ctx.character().motion_sample();
    if !entry {motion_fx::advance(ctx,sample);}
    let end = cycle[r.segment].1;
    let advance = !entry
        && r.elapsed > 5.
        && (sample >= end - 1. || ctx.character().motion_ended() || r.elapsed > end + 10.);
    if entry || advance {
        if advance {
            r.segment = (r.segment + 1) % cycle.len();
        }
        r.elapsed = 0.;
        let clip = cycle[r.segment].0;
        motion_fx::begin(ctx,clip);
        if ctx.entering_action() {
            let seg = [MotionSegment {
                clip,
                markers: &[],
                transition: MotionSegment::ON_END,
            }];
            ctx.tick_motion_sequence_with(0, &seg, |_, _| 6., |_, _, _, _| {}, |_| {});
        } else {
            ctx.play_clip_blended(clip, 0, 6.);
        }
        if clip == 5 {
            crate::sound_bank(ctx).play_monster_at(ctx, 6, ctx.character().position());
        }
    }
    ctx.set_motion_speed(1.);
    with_state(ctx, |s| s.ride = r);
}
