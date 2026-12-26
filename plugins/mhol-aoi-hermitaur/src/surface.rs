fn ice_six(ctx: &MonsterContext<'_>) -> bool {
    if ctx.character().area() != 6 {
        return false;
    }
    let status = unsafe { *((ctx.actor_address() + 5160) as *const u32) };
    let map = if status != 0 {
        unsafe { *((status + 23734) as *const u8) }
    } else {
        0
    };
    map % 100 == 14
        || matches!(
            mhgu_sdk::scene::Scene::current(),
            Some(mhgu_sdk::scene::Scene::Quest(q)) if q.map_id().0 == 14
        )
}
fn detach(ctx: &mut MonsterContext<'_>) {
    if let Some(Some(f)) = with_state(ctx, |s| {
        s.ai.cancel();
        s.flight.take()
    }) {
        if f.lifted && ice_six(ctx) {
            ctx.set_simulation_position(f.floor);
        }
    }
}
fn surface(ctx: &mut MonsterContext<'_>, a: ActionId, k: usize, dt: f32) -> bool {
    if k == 2 {
        return false;
    }
    if !ctx.locally_owned() {
        // Guest plays the matching approach run clip during wall/ceiling approach actions
        // while `0xa8138` (`guest_body_pose`) tracks host position, yaw, and ceiling lift.
        if matches!(a.slot, 135 | 136) {
            audio::advance(ctx, 2, ctx.entering_action());
            let angry = is_angry(ctx);
            advance_fx(ctx, k, 2, ctx.entering_action(), angry);
            let run_clip = claw_clip(ctx, k, 2);
            ctx.tick_motion_sequence_with(
                0,
                &[MotionSegment {
                    clip: run_clip,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                }],
                |_, _| 3.,
                |_, _, _, _| {},
                |ctx| ctx.restart_motion_sequence(),
            );
            ctx.set_motion_speed(1.15 * speed_scale(k, angry));
            return true;
        }
        return false;
    }
    let Some(Some(mut f)) = with_state(ctx, |s| s.flight) else {
        return false;
    };
    if !ice_six(ctx) || target(ctx).is_none() || f.age > 3600. {
        detach(ctx);
        ctx.close_attacks();
        ctx.resume_emc_at_state(1);
        return true;
    }
    f.age += dt;
    if matches!(a.slot, 135 | 136) {
        let p = ctx.simulation_position();
        let b = Bearing::between_xz((p[0], p[2]), (f.floor[0], f.floor[2]));
        let reach = if f.side { 75. } else { 115. };
        if b.distance <= reach {
            if f.side {
                ctx.set_simulation_position(f.floor);
                let yaw =
                    Bearing::between_xz((f.floor[0], f.floor[2]), (f.anchor[0], f.anchor[2])).yaw;
                f.yaw = yaw.units();
                ctx.set_yaw(yaw);
            } else {
                // Anchor directly above current ground point when under roof.
                f.floor = p;
                f.anchor = [p[0], f.anchor[1], p[2]];
            }
            with_state(ctx, |s| s.flight = Some(f));
            ctx.resume_emc_at_state(1);
            return true;
        }
        // Track approach progress instead of aborting immediately on a single long-range raycast.
        if b.distance + 4. < f.best_dist {
            f.best_dist = b.distance;
            f.stall = 0.;
        } else {
            f.stall += dt;
        }
        let lift = |[x, y, z]: [f32; 3]| [x, y + 85., z];
        let step_to = mhgu_sdk::geometry::world_offset(p, b.yaw, [0., 0., b.distance.min(120.)]);
        let near_block = ctx.terrain_blocks_path(lift(p), lift(step_to)) == Some(true);
        if f.age > 420. || f.stall > 45. || (near_block && f.stall > 18.) {
            detach(ctx);
            ctx.close_attacks();
            ctx.resume_emc_at_state(1);
            return true;
        }
        ctx.set_yaw(b.yaw);
        with_state(ctx, |s| s.flight = Some(f));
        audio::advance(ctx, 2, ctx.entering_action());
        let angry = is_angry(ctx);
        advance_fx(ctx, k, 2, ctx.entering_action(), angry);
        let run_clip = claw_clip(ctx, k, 2);
        // GU applies the Run root channel and resolves ground collision.
        ctx.tick_motion_sequence_with(
            0,
            &[MotionSegment {
                clip: run_clip,
                markers: &[],
                transition: MotionSegment::ON_END,
            }],
            |_, _| 3.,
            |_, _, _, _| {},
            |ctx| ctx.restart_motion_sequence(),
        );
        let base_spd = if b.distance > 350. { 1.45 } else { 0.86 };
        ctx.set_motion_speed(base_spd * speed_scale(k, angry));
        return true;
    }
    let Some((c, _)) = ai::action(k, a.slot) else {
        return false;
    };
    let prev_clip = with_state(ctx, |s| s.clip).unwrap_or(c);
    let end = !ctx.entering_action() && prev_clip == c && ctx.character().motion_ended();
    let t = if ctx.entering_action() || prev_clip != c {
        0.
    } else if end {
        1.
    } else {
        ctx.character().motion_sample() / (CLIPS[k][c as usize].yaw.len() - 1).max(1) as f32
    };
    if f.side {
        ctx.set_yaw(Angle::from_units(f.yaw));
    } else if matches!(c, 79 | 87 | 88 | 89 | 90 | 91) {
        if let Some((aim, _, d)) = target(ctx) {
            steer(ctx, aim, 135.);
            let loop_clip = 89 + k as u16;
            if c == loop_clip && d > [200., 400.][k] {
                let delta = mhgu_sdk::geometry::world_offset(
                    [0.; 3],
                    Angle::from_units(ctx.yaw()),
                    [0., 0., dt * 700. / 60.],
                );
                f.dash(delta);
            }
        }
    }
    let (p, landed) = f.pose(k, c, t);
    if f.lifted {
        ctx.suppress_terrain_correction();
        ctx.set_motion_pose(p, Angle::from_units(ctx.yaw()));
    } else {
        ctx.set_simulation_position(p);
    }

    with_state(ctx, |s| s.flight = if landed { None } else { Some(f) });
    false
}

include!("water.rs");
fn water(ctx: &MonsterContext<'_>, k: usize, clip: u16, previous: f32, frame: f32) {
    if k == 2 || frame <= previous || !frame.is_finite() {
        return;
    }
    for &(kind, c, lo, hi, joint, fx_kind, tip) in JETS {
        if k != kind || c != clip || !(lo..hi).contains(&(frame as u32)) {
            continue;
        }
        let cadence = if fx_kind == 1 { 18 } else { 10 };
        if previous as u32 >= lo && (previous as u32 - lo) / cadence == (frame as u32 - lo) / cadence
        {
            return;
        }
        let Some(m) = ctx.character().joint_transform(joint) else {
            return;
        };
        let route = if fx_kind == 1 && k == 0 { 2 } else { 1 };
        let steps = if fx_kind == 1 { 1 } else { 5 };
        for step in 0..=steps {
            let frac = if fx_kind == 1 {
                0.35 + 0.65 * step as f32 / steps as f32
            } else {
                step as f32 / steps as f32
            };
            let pos = mhgu_sdk::particle::transform_offset(&m, tip.map(|v| v * frac));
            if !pos.iter().all(|x| x.is_finite()) {
                break;
            }
            if pos[1] < ctx.ground_height() - 80. {
                break;
            }
            emit_fx(k, route, pos, ctx.yaw());
        }
    }
}
