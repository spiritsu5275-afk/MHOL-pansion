fn reaction(ctx: &mut MonsterContext<'_>, a: ActionId, dt: f32) {
    ctx.close_attacks();
    let timed = matches!(a.slot,29..=32|69|96..=102);
    let entry = ctx.entering_action();
    let duration = ctx.ailment_frames();
    let Some((c, age, saved)) = with_state(ctx, |s| {
        if entry || s.react == 0 {
            s.react = match a.slot {
                29 => 11,
                30 => 12,
                31 | 96..=102 => 9,
                32 => 15,
                69 => 13,
                167 => 18,
                _ => {
                    let chosen = if ctx.locally_owned() {
                        core::mem::take(&mut s.injury)
                    } else {
                        s.synced_injury.take().unwrap_or_else(|| core::mem::take(&mut s.injury))
                    };
                    if chosen == 0 { 7 } else { chosen }
                }
            };
            s.elapsed = 0.;
            s.duration = duration;
        }
        s.elapsed += dt;
        (s.react, s.elapsed, s.duration)
    }) else {
        return;
    };
    audio::advance(ctx, c, entry);
    let k = kind(ctx);
    let angry = is_angry(ctx);
    let end = !entry
        && age > 4.
        && (ctx.character().motion_ended()
            || age > CLIPS[k][c as usize].yaw.len() as f32 + 15.);
    let expired = duration <= 0. && (a.slot < 96 || ctx.trap_frames() <= 0.);
    if entry {
        let seg = [MotionSegment {
            clip: claw_clip(ctx, k, c),
            markers: &[],
            transition: MotionSegment::ON_END,
        }];
        ctx.tick_motion_sequence_with(0, &seg, |_, _| 4., |_, _, _, _| {}, |_| {});
    } else if a.slot == 29 && end || a.slot == 30 && expired {
        if ctx.locally_owned() {
            if a.slot == 29 {
                ctx.set_ailment_frames(saved)
            }
            ctx.request_action(
                ActionId::new(10, if a.slot == 29 { 30 } else { 69 }),
                TransitionMode::Interrupt,
            );
        }
    } else if end || timed && expired && matches!(c, 9 | 14) {
        let next = match c {
            21 => 22,
            22 => 23,
            15 => 14,
            18 => 19,
            19 => 20,
            9 if expired => 10,
            14 if expired => 16,
            9 | 12 | 14 => c,
            _ => 0,
        };
        if next == 0 {
            if ctx.locally_owned() {
                if timed && a.slot < 96 {
                    ctx.finish_timed_ailment()
                }
                ctx.resume_emc_at_state(1)
            }
        } else {
            with_state(ctx, |s| {
                s.react = next;
                s.elapsed = 0.;
            });
            ctx.play_clip_blended(claw_clip(ctx, k, next), 0, 3.);
        }
    }
    ctx.set_motion_speed(speed_scale(k, angry));
}
