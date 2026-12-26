fn steer(ctx: &mut MonsterContext<'_>, delta: Pos, degrees: f32, dt: f32) {
    if delta[0].abs() + delta[2].abs() < 0.01 {
        return;
    }
    let aim = Bearing::between_xz((0., 0.), (delta[0], delta[2])).yaw;
    let cur = Angle::from_units(ctx.yaw());
    let step = (degrees * dt * (65536. / 21600.)) as i32;
    ctx.set_yaw(cur.offset(i32::from(cur.delta_to(aim)).clamp(-step, step)));
}

// A clip change must reset GU's sequence cursor. Changing the segment slice alone
// leaves the previous motion playing until its end, notably on hover -> strike.
fn animate(ctx: &mut MonsterContext<'_>, clip: u16, speed: f32) {
    let (changed, mount) = with_fly(ctx, |st| {
        (core::mem::replace(&mut st.clip, clip) != clip, st.mount as u32)
    })
    .unwrap_or_default();
    play_clip(ctx, clip, speed, changed, mount, scene_frames().clamp(0., 3.));
}

fn play_clip(ctx: &mut MonsterContext<'_>, clip: u16, speed: f32, changed: bool, mount: u32, dt: f32) {
    let restart = changed || ctx.character().motion_ended() || ctx.entering_action();
    if restart {
        ctx.restart_motion_sequence();
    }
    let seg = [MotionSegment {
        clip,
        markers: &[],
        transition: MotionSegment::ON_END,
    }];
    let first = if changed && matches!(clip, CLIP_FLY | CLIP_SPRINT) {
        if clip == CLIP_FLY { mount * 26 } else { mount * 3 }
    } else {
        0
    };
    let blend = if clip == CLIP_ACCEL {
        3.
    } else if clip == CLIP_FLY || clip == CLIP_BRAKE {
        9.
    } else {
        4.
    };
    ctx.tick_motion_sequence_with(first, &seg, |_, _| blend, |_, _, _, _| {}, |_| {});
    ctx.set_motion_speed(speed);
    flight_effects(ctx, clip, restart, dt * speed);
}

fn enter_flight_orbit(ctx: &mut MonsterContext<'_>) {
    ctx.close_attacks();
    with_fly(ctx, |st| {
        st.order = None;
        st.destination = None;
        st.age = 0.;
        st.pursuing = true;
        st.transition = 0.;
        st.velocity = [0.; 3];
    });
    if ctx.locally_owned() {
        ctx.request_action(ActionId::new(3, ACT_ORBIT), TransitionMode::Interrupt);
    }
}

// Preserve the flight controller's height independently of GU ground resolution.
fn flight_position(ctx: &MonsterContext<'_>) -> Pos {
    let mut p = ctx.simulation_position();
    if let Some(Some(y)) = with_fly(ctx, |s| s.altitude) {
        p[1] = y;
    }
    p
}

fn commit_flight(ctx: &mut MonsterContext<'_>, p: Pos) {
    if !ctx.locally_owned() || !p[1].is_finite() {
        return;
    }
    with_fly(ctx, |s| s.altitude = Some(p[1]));
    ctx.set_simulation_position(p);
}

#[derive(Clone, Copy)]
struct FloorSample {
    at: Pos,
    area: u8,
    height: f32,
    age: f32,
}

// Only the free orbit can reuse a recent height. Keep all segment tests,
// ground-level movement, raid, dive, gather and attack probes synchronous.
impl FlyState {
    fn orbit_floor(&mut self, ctx: &MonsterContext<'_>, boss: &BossSnapshot, probe: Pos, origin_y: f32) -> Option<f32> {
        if !boss.gather_active && let Some(s) = self.floor_sample {
            let dx = probe[0] - s.at[0];
            let dz = probe[2] - s.at[2];
            let clearance = probe[1] - 105. - s.height;
            if s.age < 5. && s.area == boss.area && dx*dx + dz*dz < 64.*64.
                && (90. ..=1010.).contains(&clearance) && (s.height - boss.pos[1]).abs() < 480.
            {
                return Some(s.height);
            }
        }
        let height = ctx.character().floor_at([probe[0], origin_y + 180., probe[2]])
            .filter(|h| (h - boss.pos[1]).abs() < 480.);
        self.floor_sample = height.map(|height| FloorSample { at: probe, area: boss.area, height, age: 0. });
        height
    }
}

fn follow_boss(ctx: &mut MonsterContext<'_>, boss: &BossSnapshot, dt: f32, slot: usize) {
    let mut pos = ctx.simulation_position();
    let local = ctx.locally_owned();
    let Some((vel, clip, changed, mount)) = with_slot(ctx, slot, |st| {
        if let Some(y) = st.altitude { pos[1] = y; }
        let was_fast = st.pursuing;
        let mut goal = boss.anchors[st.mount];
        if boss.gather_active {
            // Preserve GU EX's interruptible charge ring independently of OL commands.
            let direction = if st.mount % 2 == 0 { 1. } else { -1. };
            st.gather_angle += 0.045 * dt * direction;
            // Use a common vertical phase even for the counter-rotating actors.
            let initial = st.mount as f32 * core::f32::consts::TAU / MAX_ARBITER_FLIES as f32;
            let wave = initial + (st.gather_angle - initial) * direction * 1.2;
            goal = [
                boss.pos[0] + 245. * libm::sinf(st.gather_angle),
                boss.pos[1] + 175. + 58. * libm::sinf(wave),
                boss.pos[2] + 245. * libm::cosf(st.gather_angle),
            ];
        }
        // The LMT body is already ~105 cm above the simulation origin.
        goal[1] -= 105.;
        let mut left = dt;
        while left > 0. {
            let step = left.min(1.);
            left -= step;
            if let Some(s) = &mut st.floor_sample { s.age += step; }
            let drift = if boss.gather_active {
                [0.; 3]
            } else {
                boss.drift[st.mount]
            };
            let waypoint = core::array::from_fn(|i| goal[i] - drift[i] * (left + step));
            let d = distance(pos, waypoint);
            let speed = if boss.gather_active {
                22.
            } else {
                flight::follow(&mut st.pursuing, d)
            };
            // Match the socket's velocity, then close the remaining gap. A plain
            // distance-only pursuit cuts through bends on the fast Guard tracks.
            let stride = if boss.gather_active { speed } else { speed.min(d * 0.09) };
            let k = (stride / d.max(0.001)).clamp(0., 1.);
            let target: Pos = core::array::from_fn(|i| pos[i] + (waypoint[i] - pos[i]) * k);
            let desired = core::array::from_fn(|i| target[i] - pos[i] + drift[i]);
            let mut limited = flight::approach(
                [0.; 3],
                desired,
                if boss.gather_active {
                    22.
                } else if st.pursuing {
                    100. / 3.
                } else {
                    15.
                },
            );
            if !boss.gather_active {
                // Horizontal pursuit during a rush must not consume the climb
                // budget. Track the moving socket's vertical channel separately.
                limited[1] = (drift[1] + (waypoint[1] - pos[1]) * 0.14).clamp(-12., 12.);
                let cap2 = 10000. / 9. - limited[1] * limited[1];
                if limited[0]*limited[0] + limited[2]*limited[2] > cap2 {
                    let horizontal = libm::hypotf(limited[0], limited[2]);
                    let cap = libm::sqrtf(cap2);
                    limited[0] *= cap / horizontal;
                    limited[2] *= cap / horizontal;
                }
            }
            let decay = if boss.gather_active { 0.82 } else { 0.76 };
            let blend = 1. - if step == 1. { decay } else { libm::powf(decay, step) };
            for i in 0..3 {
                st.velocity[i] += (limited[i] - st.velocity[i]) * blend;
            }
            let [x, y, z] = st.velocity.map(|v| v * step);
            let from = [pos[0], pos[1] + 105., pos[2]];
            for (sx, sz) in [(x, z), (-z * 0.8, x * 0.8), (z * 0.8, -x * 0.8)] {
                let probe = [from[0] + sx, from[1] + y, from[2] + sz];
                if ctx.terrain_blocks_path(from, probe) == Some(true) {
                    continue;
                }
                let floor = st.orbit_floor(ctx, boss, probe, pos[1]);
                // The high formation reaches 11.37 m. Probe down from above it.
                let height = floor.map_or(pos[1] + y, |f| (pos[1] + y).clamp(f, f + 1100.));
                pos = [
                    probe[0],
                    height.clamp(pos[1] - 12. * step, pos[1] + 12. * step),
                    probe[2],
                ];
                break;
            }
        }
        let clip = if boss.gather_active {
            st.transition = 0.;
            CLIP_STRIKE_CIRCLE
        } else {
            if st.pursuing != was_fast || !matches!(st.clip, CLIP_FLY | CLIP_SPRINT | CLIP_ACCEL | CLIP_BRAKE)
            {
                // FlyToSprit lasts 5 CAF frames. Use the OL 29% mid-flight recovery
                // window for braking so another pursuit can take over immediately.
                st.transition = if st.pursuing {
                    10.
                } else if was_fast && st.clip != u16::MAX {
                    49.
                } else {
                    0.
                };
            }
            let trans = st.transition > 0.;
            st.transition = (st.transition - dt).max(0.);
            match (st.pursuing, trans) {
                (true, true) => CLIP_ACCEL,
                (true, false) => CLIP_SPRINT,
                (false, true) => CLIP_BRAKE,
                (false, false) => CLIP_FLY,
            }
        };
        if local && pos[1].is_finite() {
            st.altitude = Some(pos[1]);
        }
        let changed = core::mem::replace(&mut st.clip, clip) != clip;
        (st.velocity, clip, changed, st.mount as u32)
    }) else {
        return;
    };
    if local && pos[1].is_finite() {
        ctx.set_simulation_position(pos);
    }
    if vel[0]*vel[0] + vel[2]*vel[2] > 0.55*0.55 {
        steer(ctx, vel, 300., dt);
    }
    play_clip(ctx, clip, if boss.gather_active { 1.45 } else { 1. }, changed, mount, dt);
}

fn attack(ctx: &mut MonsterContext<'_>, dt: f32) {
    let Some((Some(order), mut destination, age)) = with_fly(ctx, |st| (st.order, st.destination, st.age))
    else {
        // Remote action without local target data: follow the owner's transform.
        if ctx.locally_owned() {
            enter_flight_orbit(ctx);
        } else {
            animate(ctx, CLIP_STRIKE_CIRCLE, 1.);
        }
        return;
    };
    let current = flight_position(ctx);
    commit_flight(ctx, current);
    let mut remaining = dt;
    let mut flight_age = age;
    if destination.is_none() {
        let lead = order.windup();
        animate(ctx, order.clip(), 1.);
        if age + dt < lead {
            with_fly(ctx, |st| st.age += dt);
            return;
        }
        // GetTargetPosByID occurs once AFTER the startup clip, never mid-flight.
        destination = match order {
            Order::Hunter(..) => order.destination(ctx.hunters_in_area()),
            Order::Direct(p) | Order::Point(p, _) => Some(p),
        };
        let Some(mut goal) = destination else {
            enter_flight_orbit(ctx);
            return;
        };
        if !matches!(order, Order::Hunter(..)) {
            if let Some(f) = ctx
                .character()
                .floor_at([goal[0], goal[1] + 180., goal[2]])
                .filter(|&f| (f - goal[1]).abs() < 350.)
            {
                goal[1] = f;
            }
        }
        destination = Some(goal);
        remaining = (age + dt - lead).max(0.);
        flight_age = 0.;
        with_fly(ctx, |st| st.destination = destination);
    }
    let Some(goal) = destination else { return };
    animate(ctx, CLIP_STRIKE_CIRCLE, 1.);
    let start = flight_position(ctx);
    steer(
        ctx,
        core::array::from_fn(|i| goal[i] - start[i]),
        order.turn(),
        dt,
    );
    let mut pos = start;
    let mut impact = distance(pos, goal) < 100. || flight_age >= order.timeout();
    while !impact && remaining > 0. {
        let step = remaining.min(1.);
        remaining -= step;
        let travel = order.travel(flight_age, step);
        flight_age += step;
        let mut next = flight::approach(pos, goal, travel);
        let from = [pos[0], pos[1] + 75., pos[2]];
        let to = [next[0], next[1] + 75., next[2]];
        if ctx.terrain_blocks_path(from, to) == Some(true) {
            impact = true;
            break;
        }
        if let Some(floor) = ctx
            .character()
            .floor_at([next[0], pos[1] + 150., next[2]])
            .filter(|f| (f - pos[1]).abs() <= 400.)
        {
            if next[1] < floor - 1. {
                impact = true;
                break;
            }
            next[1] = next[1].max(floor);
        }
        pos = next;
        impact = distance(pos, goal) < 100. || flight_age >= order.timeout();
    }
    commit_flight(ctx, pos);
    with_fly(ctx, |st| st.age = flight_age);
    if impact && ctx.locally_owned() {
        strike_impact(ctx);
    }
}
