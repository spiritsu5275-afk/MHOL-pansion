fn kind(ctx: &MonsterContext<'_>) -> usize {
    if ctx.kind() == port::SPECIES2 {
        2
    } else if ctx.kind() == port::SPECIES1 {
        1
    } else {
        0
    }
}
fn is_angry(ctx: &MonsterContext<'_>) -> bool {
    ctx.is_enraged() || with_state(ctx, |s| s.fury > 0.).unwrap_or(false)
}
const AOI_EX_QUEST: u32 = 16000302;

fn is_aoi_ex(k: usize) -> bool {
    k == 2
        && matches!(
            mhgu_sdk::scene::Scene::current(),
            Some(mhgu_sdk::scene::Scene::Quest(q)) if q.number() == AOI_EX_QUEST
        )
}

fn aoi_limits(ex: bool) -> (i32, i32, i32, u32) {
    if ex {
        (850, 1200, 2400, 1100)
    } else {
        (350, 500, 1150, 640)
    }
}

fn speed_scale(k: usize, angry: bool) -> f32 {
    if k == 0 {
        if angry { 1.05 * 1.10 } else { 1.05 }
    } else if is_aoi_ex(k) {
        1.20
    } else {
        1.0
    }
}
fn claw_clip(ctx: &MonsterContext<'_>, k: usize, clip: u16) -> u16 {
    if k < 2 && option_env!("EM151_REVIEW").is_none() && !is_angry(ctx) {
        claw_data::CLOSED[k]
            .get(clip as usize)
            .copied()
            .unwrap_or(clip)
    } else {
        clip
    }
}
#[inline(never)]
fn emit_fx(k: usize, route: usize, pos: [f32; 3], yaw: u16) {
    if option_env!("EM151_REVIEW").is_none() {
        unsafe {
            fx_bank::FX_BANKS[k].emit(route, mhgu_sdk::particle::Anchor::World(pos, yaw));
        }
    }
}
fn advance_fx(ctx: &MonsterContext<'_>, k: usize, clip: u16, start: bool, angry: bool) {
    if option_env!("EM151_REVIEW").is_some() {
        return;
    }
    let sample = if start {
        0.
    } else {
        ctx.character().motion_sample()
    };
    if !sample.is_finite() {
        return;
    }
    let prev = with_state(ctx, |s| {
        let prev = if start || s.fx_clip != clip || sample + 1. < s.fx_sample {
            -1.
        } else {
            s.fx_sample
        };
        s.fx_clip = clip;
        s.fx_sample = sample.max(prev);
        prev
    })
    .unwrap_or(sample);
    if prev >= sample {
        return;
    }
    let table = fx_bank::FX_EVENTS[k];
    let first = table.partition_point(|e| e.clip < clip);
    let yaw = ctx.yaw();
    let base_pos = ctx.simulation_position();
    for ev in &table[first..] {
        if ev.clip != clip {
            break;
        }
        if ev.enraged_only && !angry {
            continue;
        }
        let f = ev.frame as f32;
        if f > sample {
            continue;
        }
        if f > prev {
            let pos = if ev.bone == u16::MAX {
                base_pos
            } else {
                ctx.character()
                    .joint_position(ev.bone)
                    .filter(|p| p.iter().all(|x| x.is_finite()))
                    .unwrap_or(base_pos)
            };
            emit_fx(k, ev.route as usize, pos, yaw);
        }
    }
}
fn draw(ctx: &mut MonsterContext<'_>) {
    let shield = kind(ctx) == 2;
    let enraged = is_angry(ctx);
    let (b, shell, broken) = with_state(ctx, |s| {
        if !shield && s.ai.shell == 0 {
            let spawn = ctx.spawn();
            s.ai.shell = field::initial_shell(
                (spawn.kind as u32) << 16
                    ^ spawn.set_id as u32
                    ^ (spawn.revision as u32).wrapping_mul(0x9e3779b9),
            );
        }
        (s.breaks, s.ai.shell, s.ai.broken)
    })
    .unwrap_or(([0; 3], 3, false));
    // OL enables both layers at spawn. Shed them independently at two thresholds.
    // For Aoi Hermitaur (shield), switch claw crystal groups between calm (7, 1, 2, 5, 6)
    // and enraged golden-tip crystals (8, 9, 10, 11, 12).
    let mask = if shield {
        let (claw, shell, _, _) = aoi_limits(is_aoi_ex(2));
        let base_crys = if enraged { 1 << 8 } else { 1 << 7 };
        let l_crys = if enraged {
            if b[0] < claw {
                (1 << 9) | (1 << 11)
            } else if b[0] < claw * 2 {
                1 << 11
            } else {
                0
            }
        } else if b[0] < claw {
            (1 << 1) | (1 << 5)
        } else if b[0] < claw * 2 {
            1 << 5
        } else {
            0
        };
        let r_crys = if enraged {
            if b[1] < claw {
                (1 << 10) | (1 << 12)
            } else if b[1] < claw * 2 {
                1 << 12
            } else {
                0
            }
        } else if b[1] < claw {
            (1 << 2) | (1 << 6)
        } else if b[1] < claw * 2 {
            1 << 6
        } else {
            0
        };
        let shell_bits = if b[2] < shell {
            24
        } else if b[2] < shell * 2 {
            16
        } else {
            0
        };
        1 | base_crys | l_crys | r_crys | shell_bits
    } else {
        // GU A3CB0 intersects the BDD mask with the *actor's* disabled-parts bits.
        let bit = if broken { 0 } else { 1u16 << (shell - 1) };
        unsafe {
            let status = *((ctx.actor_address() + 5160) as *const u32);
            let parts = (status + 0x3b4) as *mut u16;
            *parts = (*parts & !0x7000) | ((7 ^ bit) << 12);
        }
        1 | (u32::from(bit) << 3) | if b[0] < 410 { 2 } else { 0 } | if b[1] < 410 { 4 } else { 0 }
    };
    let current = unsafe { *((ctx.actor_address() + 272) as *const u32) };
    for j in 0..if shield { 13 } else { 6 } {
        if (current ^ mask) & (1 << j) != 0 {
            ctx.set_draw_group_visible(j, mask & (1 << j) != 0)
        }
    }
}
unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    draw(ctx)
}
extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    if let Some(i) = ctx.roster_slot() {
        drop(ACTORS.with(|a| a.get_mut(i).and_then(Option::take)))
    }
    audio::preload(ctx);
    draw(ctx)
}
extern "C" fn on_damage_queued(ctx: &MonsterContext<'_>, part: u8, amount: i32) {
    if amount <= 0 || !ctx.locally_owned() {
        return;
    }
    let enraged = ctx.is_enraged();
    let k = kind(ctx);
    let (aoi_claw, aoi_shell, aoi_stagger, _) = aoi_limits(is_aoi_ex(k));
    with_state(ctx, |s| {
        if s.guard {
            s.counter = true;
            return;
        }
        if s.ai.immune || (part == 6 && s.ai.broken) {
            return;
        }
        if !enraged && s.fury <= 0. {
            s.rage = s.rage.saturating_add(amount)
        }
        if let Some(j) = match part {
            1 => Some(0),
            5 => Some(1),
            6 => Some(2),
            _ => None,
        } {
            let before = s.breaks[j];
            s.breaks[j] = before.saturating_add(amount);
            let threshold = if k == 2 {
                if j == 2 { aoi_shell } else { aoi_claw }
            } else if j == 2 {
                [700, 1000][k]
            } else {
                410
            };
            if before / threshold < s.breaks[j] / threshold
                && before / threshold < (if k == 2 { 2 } else { 1 })
            {
                s.injury = if k == 2 {
                    [50, 51, 45][j]
                } else {
                    if j == 2 {
                        s.ai.broken = true;
                        s.breaks[2] = 0;
                        [[103, 104, 60], [114, 115, 60]][k][(s.ai.shell.max(1) - 1) as usize]
                    } else {
                        [59, 58][j]
                    }
                };
                s.flinch = true;
            }
        }

        s.stagger = s.stagger.saturating_add(amount);
        if s.flinch {
            s.stagger = 0;
        }
        if s.stagger >= [1050, 1200, aoi_stagger][k] && s.stagger_lock <= 0. {
            if !s.flinch {
                s.injury = match (k, part) {
                    (2, 1) => 55,
                    (2, 5) => 54,
                    (2, 3) => 53,
                    (2, 4) => 46,
                    (2, _) => 44,
                    (_, 1) => 55,
                    (0, 5) => 111,
                    (1, 5) => 122,
                    (_, 0) => 57,
                    (_, 3) => 18,
                    (_, 4) => 21,
                    _ => 7,
                };
            }
            s.flinch = true;
            s.stagger = 0
        }
    });
}
fn sense(s: &Brain, angle: i16, cm: f32, angry: bool, ex: bool) -> ai::Sense {
    let claw = aoi_limits(ex).0;
    ai::Sense {
        angle: angle as f32 * (360. / 65536.),
        cm,
        angry,
        parts: [(s.breaks[0] / claw).min(2), (s.breaks[1] / claw).min(2)],
        difficulty: 3,
    }
}
fn decide(ctx: &MonsterContext<'_>) -> u8 {
    let Some((_, a, d)) = target(ctx) else {
        with_state(ctx, |s| s.ai.cancel());
        return 147;
    };
    let k = kind(ctx);
    let ex = is_aoi_ex(k);
    let position = ctx.simulation_position();
    let routes = if k < 2 && ice_six(ctx) {
        [
            field::Flight::plan(position, false),
            field::Flight::plan(position, true),
        ]
    } else {
        [None; 2]
    };
    with_state(ctx, |s| {
        let p = sense(s, a, d, ctx.is_enraged() || s.fury > 0., ex);
        s.ai.routes = routes.map(|r| r.is_some());
        let slot =
            s.ai.next(k, p, ctx.actor_address() ^ 0x9e3779b9 ^ (k as u32 * 65537));
        if matches!(slot, 135 | 136) {
            s.flight = routes[(slot - 135) as usize];
        }
        slot
    })
    .unwrap_or(147)
}
unsafe extern "C" fn choose_action(
    ctx: &mut MonsterContext<'_>,
    requested: ActionId,
    mode: TransitionMode,
) -> ActionDecision {
    if !ctx.locally_owned() || ctx.health().0 == 0 || requested.group != 3 || ctx.emc_table() == 2 {
        return ActionDecision::Native;
    }
    let slot = match requested.slot {
        128 if with_state(ctx, |s| s.opening) == Some(true) => 129,
        146 if option_env!("EM151_REVIEW").is_none() => decide(ctx),
        _ => return ActionDecision::Native,
    };
    ActionDecision::Replace {
        action: ActionId::new(3, slot),
        mode,
    }
}
#[inline(never)]
fn warn_ground(k: usize, pos: [f32; 3], yaw: u16) {
    emit_fx(k, 0, pos, yaw);
}
fn play(ctx: &mut MonsterContext<'_>, list: &[u16], combat: bool) {
    let k = kind(ctx);
    let data = CLIPS[k];
    let angry = is_angry(ctx);
    let entry = ctx.entering_action();
    let active = with_state(ctx, |s| {
        if !entry && list.contains(&s.clip) {
            s.clip
        } else {
            list[0]
        }
    })
    .unwrap_or(list[0]);
    audio::advance(ctx, active, entry);
    advance_fx(ctx, k, active, entry, angry);
    let mapped: [u16; 4] = core::array::from_fn(|j| {
        if j < list.len() {
            claw_clip(ctx, k, list[j])
        } else {
            0
        }
    });
    let seg: [MotionSegment; 4] = core::array::from_fn(|j| {
        let base = list.get(j).copied().unwrap_or(0);
        MotionSegment {
            clip: mapped[j],
            markers: data[base as usize].markers,
            transition: MotionSegment::ON_END,
        }
    });
    let sample = ctx.character().motion_sample();
    if k == 1 && data[active as usize].rows.iter().all(|&row| row < 0) {
        ctx.close_attacks();
    }
    if combat && data[active as usize].warning > 0 {
        let previous = with_state(ctx, |s| s.sample).unwrap_or(0.);
        if entry
            || [14., 28.]
                .iter()
                .any(|&t| previous < t && t <= sample && sample < 42.)
        {
            warn_ground(k, ctx.simulation_position(), ctx.yaw());
        }
        if k == 2 && !entry && previous < 52. && sample >= 52. {
            crystals::scatter(ctx.simulation_position(), ctx.yaw());
        }
    }
    if combat && k < 2 && matches!(active, 79 | 94 | 116 | 117) && !entry {
        let old = with_state(ctx, |s| s.sample).unwrap_or(0.);
        water(ctx, k, active, old, sample);
    }
    let Some(delta) = with_state(ctx, |s| {
        let a = data[s.clip as usize].yaw;
        if !list.contains(&s.clip)
            || !sample.is_finite()
            || sample <= s.sample
            || ctx.entering_action()
        {
            return 0;
        }
        s.sample = sample;
        let f = sample;
        let j = (f as usize).min(a.len() - 1);
        let angle =
            a[j] + ((a[(j + 1).min(a.len() - 1)] - a[j]) as f32 * (f - libm::floorf(f))) as i32;
        let d = angle - s.curve;
        s.curve = angle;
        d
    }) else {
        return;
    };
    if delta != 0 {
        ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(delta as u16)))
    }
    if combat && !ctx.entering_action() {
        // OL AnimSequenceSetInput runs the locomotion controller alongside the clip.
        // These CAFs have zero yaw. Integrate only the active time, including boundary ticks.
        let age = with_state(ctx, |s| s.action_age).unwrap_or(0.);
        let dt = scene_frames().clamp(0., 3.);
        match (k, list[0]) {
            (0 | 1, c @ (49 | 50)) => {
                let spin = |t: f32| ((t - 33.).clamp(0., 60.) * 32768. / 60.) as i32;
                let delta = (spin(age) - spin(age - dt)) * if c == 49 { 1 } else { -1 };
                if delta != 0 {
                    ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(delta));
                }
            }
            (2, c @ (40 | 41 | 152 | 153 | 126)) if ctx.locally_owned() => {
                let (window, speed, offset) = if c == 126 {
                    (dt, 70., 32768)
                } else {
                    (
                        (age - 36.).clamp(0., 45.) - (age - dt - 36.).clamp(0., 45.),
                        135.,
                        0,
                    )
                };
                if window > 0.
                    && let Some((aim, _, _)) = target(ctx)
                {
                    let yaw = Angle::from_units(ctx.yaw());
                    ctx.set_yaw(yaw.step_toward(
                        aim.offset(offset),
                        (window * speed * 65536. / 21600.) as u16,
                    ));
                }
            }
            _ => (),
        }
    }
    let mut done = false;
    let base_of = |c: u16| -> u16 {
        list.iter()
            .copied()
            .enumerate()
            .find(|&(j, b)| b == c || mapped[j] == c)
            .map(|(_, b)| b)
            .unwrap_or(list[0])
    };
    ctx.tick_motion_sequence_with(
        0,
        &seg[..list.len()],
        |_, c| {
            let b = base_of(c);
            match (k, b) {
                (0, 118) => 6.,
                (0, 119) => 3.,
                (0, 120) => 4.,
                (0, 122)
                | (0 | 1, 27 | 65 | 32 | 28 | 85 | 86 | 113)
                | (2, 107 | 108 | 113 | 138) => 0.,
                _ => data[b as usize]
                    .blend
                    .min((data[b as usize].yaw.len() - 1) as f32 / 2.),
            }
        },
        |ctx, c, t, _| {
            let b = base_of(c);
            let m = &data[b as usize];
            // Close before replacing a row, including consecutive impacts on one sample.
            ctx.close_attacks();
            if t == 0 {
                with_state(ctx, |s| {
                    s.clip = b;
                    s.curve = 0;
                    s.sample = 0.;
                });
            }
            if let Ok(j) = m.markers.binary_search(&t) {
                let row = m.rows[j];
                if row >= 0 {
                    ctx.open_attack(row as u16)
                }
            }
        },
        |ctx| {
            done = true;
            ctx.close_attacks();
            if combat {
                ctx.resume_emc_at_state(EMC_COMBAT_STATE)
            } else {
                ctx.resume_emc()
            }
        },
    );
    if done {
        return;
    }
    let action = ctx.current_action();
    let base_rate = if combat && ai::action(k, action.slot).is_some_and(|(_, rate)| rate) {
        with_state(ctx, |s| {
            if ctx.locally_owned() {
                s.ai.rate(k, angry)
            } else {
                s.synced_rate.unwrap_or_else(|| s.ai.rate(k, angry))
            }
        })
        .unwrap_or(1.)
    } else {
        1.
    };
    ctx.set_motion_speed(base_rate * speed_scale(k, angry));
}

// Preserve the authored travel of ordinary LMT clips. Only the three-frame
// underground hold needs a scripted position change.
fn locomotion(ctx: &mut MonsterContext<'_>, k: usize, slot: u8, dt: f32) -> bool {
    let ex = is_aoi_ex(k);
    if k == 1 && ai::action(k, slot).is_none() {
        ctx.close_attacks();
    }
    let special = matches!(slot, ai::TURN_LEFT | ai::TURN_RIGHT | ai::UNDER);
    if ctx.locally_owned() {
        let Some((aim, a, d)) = target(ctx) else {
            with_state(ctx, |s| s.ai.cancel());
            ctx.close_attacks();
            ctx.resume_emc_at_state(1);
            return true;
        };
        let Some((p, offset, speed)) = with_state(ctx, |s| {
            (
                sense(s, a, d, ctx.is_enraged() || s.fury > 0., ex),
                s.ai.offset,
                s.ai.speed,
            )
        }) else {
            return true;
        };
        let mut wall = false;
        if speed > 0. {
            steer(
                ctx,
                aim.offset(-offset * 65536 / 360),
                speed * (if ex { 1.20 } else { 1. }) * 65536. / 21600.,
            );
            if !special || slot == ai::UNDER {
                let from = ctx.simulation_position();
                let heading = Angle::from_units(ctx.yaw()).offset(offset * 65536 / 360);
                let step = if slot == ai::UNDER {
                    dt * (if ex { 2400. } else { [1600., 1800., 2000.][k] }) / 60.
                } else {
                    80.
                };
                let mut to = mhgu_sdk::geometry::world_offset(from, heading, [0., 0., step.min(d)]);
                let lift = |[x, y, z]: [f32; 3]| [x, y + 65., z];
                let blocked = ctx.terrain_blocks_path(lift(from), lift(to));
                wall = blocked == Some(true);
                if slot == ai::UNDER {
                    wall = true;
                    if blocked == Some(false)
                        && let Some(height) = ctx.character().floor_at(to)
                        && (height - from[1]).abs() <= 55.
                    {
                        to[1] = height;
                        ctx.set_simulation_position(to);
                        wall = false;
                    }
                }
            }
        }
        if with_state(ctx, |s| s.ai.stopped(k, p, wall)) == Some(true) {
            ctx.close_attacks();
            ctx.resume_emc_at_state(1);
            return true;
        }
    }
    if special {
        let clip = match slot {
            _ if k == 2 && with_state(ctx, |s| s.ai.buried) == Some(true) => 90,
            ai::TURN_LEFT => 3,
            ai::TURN_RIGHT => 4,
            _ if k == 2 => 90,
            _ => 70,
        };
        audio::advance(ctx, clip, ctx.entering_action());
        let angry = is_angry(ctx);
        advance_fx(ctx, k, clip, ctx.entering_action(), angry);
        let actual_clip = claw_clip(ctx, k, clip);
        ctx.tick_motion_sequence_with(
            0,
            &[MotionSegment {
                clip: actual_clip,
                markers: &[],
                transition: MotionSegment::ON_END,
            }],
            |_, _| 1.,
            |_, _, _, _| {},
            |ctx| ctx.restart_motion_sequence(),
        );
        ctx.set_motion_speed(speed_scale(k, angry));
    }
    special
}
unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, a: ActionId) {
    let dt = scene_frames().clamp(0., 3.);
    let dead = a.group == 11 || ctx.health().0 == 0;
    if !ride_action(a) || dead {
        clear_ride(ctx)
    }
    let k = kind(ctx);
    let ex = is_aoi_ex(k);
    let (aoi_claw, _, _, aoi_rage) = aoi_limits(ex);
    let entry = ctx.entering_action();
    let combat = a.group == 3 && !dead && option_env!("EM151_REVIEW").is_none();
    let live = ctx.hunters_in_area();
    let lost = live.iter().all(Option::is_none);
    if !combat || lost || matches!(a.slot, 128 | 147 | ai::RAGE) {
        detach(ctx);
    }
    if k < 2 && option_env!("EM151_REVIEW").is_none() {
        let roof = with_state(ctx, |s| {
            s.flight
                .filter(|f| f.lifted && !f.side)
                .map(|f| (f.floor, f.anchor))
        })
        .flatten();
        let mut rain = with_state(ctx, |s| core::mem::take(&mut s.icicles)).unwrap_or_default();
        if dead || lost || !ice_six(ctx) {
            rain.clear();
        } else {
            rain.step(
                ctx,
                k,
                if combat {
                    ai::action(k, a.slot).map(|x| x.0)
                } else {
                    None
                },
                dt,
                roof,
                &live,
            );
        }
        with_state(ctx, |s| s.icicles = rain);
    }
    if k == 2 && option_env!("EM151_REVIEW").is_none() {
        let enraged = is_angry(ctx);
        let mut volley = with_state(ctx, |s| core::mem::take(&mut s.volley)).unwrap_or_default();
        if dead || lost {
            volley.clear();
        } else {
            volley.step(
                ctx,
                if combat {
                    ai::action(k, a.slot).map(|x| x.0)
                } else {
                    None
                },
                dt,
                enraged,
                &live,
            );
            // Emit subtle golden fluorescence shimmer on Aoi Hermitaur's intact claw crystal tips while enraged.
            let shimmer = with_state(ctx, |s| {
                if !enraged || s.ai.buried {
                    s.shimmer_cd = 0.;
                    return None;
                }
                s.shimmer_cd -= dt;
                if s.shimmer_cd <= 0. {
                    s.shimmer_cd = 24.;
                    Some([s.breaks[0] < aoi_claw * 2, s.breaks[1] < aoi_claw * 2])
                } else {
                    None
                }
            })
            .flatten();
            if let Some([l_ok, r_ok]) = shimmer {
                let yaw = ctx.yaw();
                for (ok, bone) in [(l_ok, 13u16), (r_ok, 16u16)] {
                    if ok
                        && let Some(pos) = ctx
                            .character()
                            .joint_position(bone)
                            .filter(|p| p.iter().all(|x| x.is_finite()))
                    {
                        emit_fx(2, 4, pos, yaw);
                    }
                }
            }
        }
        with_state(ctx, |s| s.volley = volley);
    }
    let shield = k == 2 && a.group == 3 && ai::action(k, a.slot).is_some_and(|(c, _)| c == 98);
    let frame = ctx.character().motion_sample();
    let Some((counter, flinch, rage)) = with_state(ctx, |s| {
        s.action_age = if entry { 0. } else { s.action_age + dt };
        s.stagger_lock = (s.stagger_lock - dt).max(0.);
        s.fury = (s.fury - dt).max(0.);
        s.native_retry = (s.native_retry - dt).max(0.);
        // Damage hooks can be chained by other mods. Compare settled HP
        // and queued damage, never add the same hit to both counters.
        let hp = ctx.health().0;
        if let Some(previous) = s.hp_before.replace(hp) {
            if s.fury <= 0. {
                s.hp_loss = s.hp_loss.saturating_add(previous.saturating_sub(hp));
            }
        }
        if entry && a.group == 3 && a.slot == ai::RAGE {
            s.fury = 3600.;
            s.hp_loss = 0;
            s.rage = 0;
            s.native_started = false;
            s.native_retry = 0.;
        }
        if entry && a.group == 10 {
            s.stagger = 0;
            s.stagger_lock = 180.;
            s.flinch = false;
        }
        s.ai.tick(dt, ctx.is_enraged() || s.fury > 0.);
        s.hate.advance(dt, &live);
        if !combat || (entry && shield) {
            s.hate.unlock();
        }
        if !combat || lost {
            s.counter = false;
            s.guard = false;
        }
        if dead || a.group != 3 || matches!(a.slot, 128 | 147 | ai::RAGE) {
            s.ai.cancel();
        }
        if entry {
            s.spent = false;
            s.guard = false;
            s.counter = false;
        }
        if a.group != 10 {
            s.react = 0
        }
        s.guard = combat && !lost && shield && !s.spent && !entry && GUARD.contains(&frame);
        let counter = shield && s.counter;
        if !shield {
            s.counter = false;
        }
        // Delay queued flinches and the anger animation until the body has
        // actually surfaced, not just until the AI scheduled the exit.
        let emerging = k == 2
            && combat
            && ai::action(k, a.slot).is_some_and(|(clip, _)| {
                CLIPS[k][clip as usize].warning > 0 && (entry || frame < 62.)
            });
        let ready = !emerging
            && s.fury <= 0.
            && !lost
            && a.slot != ai::RAGE
            && (s.hp_loss.max(s.rage.max(0) as u32) >= [620, 660, aoi_rage][k]);
        (counter, s.flinch && !emerging, ready)
    }) else {
        return;
    };
    if entry {
        ctx.close_attacks()
    }
    draw(ctx);
    if dead {
        with_state(ctx, |s| s.replica.release_guest());
        if a.group == 11 {
            slain::tick(ctx, a.slot)
        } else {
            ctx.close_attacks()
        }
        return;
    }
    tick_body(ctx, a, k, dt, entry, counter, flinch, rage);
    if ctx.locally_owned() && matches!(a.group, 3 | 10) && !ride_action(a) {
        link::send_body(ctx, a, dt);
    }
}

fn tick_body(
    ctx: &mut MonsterContext<'_>,
    a: ActionId,
    k: usize,
    dt: f32,
    entry: bool,
    counter: bool,
    flinch: bool,
    rage: bool,
) {
    if ride_action(a) {
        tick_ride(ctx, a, dt, 0);
        return;
    }
    if a.group == 10 {
        reaction(ctx, a, dt);
        return;
    }
    if a.group == 3 && option_env!("EM151_REVIEW").is_some() {
        review(ctx, k);
        return;
    }
    let travelling = ctx.emc_table() == 2
        || matches!(a.group, 1 | 2)
        || (a.group == 3 && matches!(a.slot, 240..=242));
    if travelling {
        if entry {
            ctx.close_attacks();
        }
        if ctx.locally_owned()
            && let Some(aim) = ctx.target_yaw()
        {
            steer(ctx, aim, 1200.);
        }
        let clip = match a.slot {
            240 | 242 => 1, // Walk / Limp
            _ => 2,         // Run
        };
        play(ctx, &[clip], false);
        return;
    }
    if a.group != 3 {
        play(ctx, &[0], false);
        return;
    }
    if ctx.locally_owned() {
        // Announce via the actual anger action. Commit the meter only on entry.
        // Retry GU's native timer if BD184 is temporarily unavailable.
        if with_state(ctx, |s| {
            s.fury > 0. && !s.native_started && s.native_retry <= 0.
        }) == Some(true)
        {
            let remaining = with_state(ctx, |s| s.fury).unwrap_or(0.);
            let active = ctx.start_enrage(remaining);
            with_state(ctx, |s| {
                s.native_started = active;
                s.native_retry = 60.;
            });
        }
        if rage
            && with_state(ctx, |s| !s.ai.buried && !s.ai.immune && s.flight.is_none()) == Some(true)
            && !counter
            && !flinch
        {
            if ctx.request_action(ActionId::new(3, ai::RAGE), TransitionMode::Interrupt) {
                ctx.close_attacks();
                return;
            }
        }
        if counter || (flinch && with_state(ctx, |s| !s.ai.buried) == Some(true)) {
            let next = if counter {
                ActionId::new(3, decide(ctx))
            } else {
                ActionId::new(10, 7)
            };
            if ctx.request_action(next, TransitionMode::Interrupt) {
                ctx.close_attacks();
                with_state(ctx, |s| {
                    if !counter {
                        s.ai.cancel();
                    }
                    s.flinch = false;
                    s.spent = true;
                    s.counter = false;
                    s.guard = false;
                });
                return;
            }
        }
    }
    refresh_engagement(ctx);
    if surface(ctx, a, k, dt) {
        return;
    }
    if matches!(a.slot, 128 | 129 | 146 | 147) {
        if target(ctx).is_some() {
            if a.slot == 128 {
                with_state(ctx, |s| s.opening = true);
                play(ctx, &[5], false);
                return;
            }
            if ctx.locally_owned() {
                ctx.resume_emc();
                return;
            }
        } else {
            with_state(ctx, |s| s.ai.cancel());
            audio::advance(ctx, 0, entry);
            let idle_clip = claw_clip(ctx, k, 0);
            ctx.tick_motion_sequence_with(
                0,
                &[MotionSegment {
                    clip: idle_clip,
                    markers: &[],
                    transition: MotionSegment::ON_END,
                }],
                |_, _| 4.,
                |_, _, _, _| {},
                |ctx| {
                    if ctx.locally_owned() {
                        ctx.resume_emc();
                    } else {
                        ctx.restart_motion_sequence();
                    }
                },
            );
            ctx.set_motion_speed(speed_scale(k, is_angry(ctx)));
            return;
        }
        play(ctx, &[0], false);
        return;
    }
    if a.slot == ai::RAGE {
        play(ctx, &[[6, 124, 148][k]], true);
        return;
    }
    if a.slot == ai::REST {
        play(ctx, &[0], true);
        return;
    }
    if ctx.locally_owned() && target(ctx).is_none() {
        with_state(ctx, |s| s.ai.cancel());
        ctx.close_attacks();
        ctx.resume_emc_at_state(1);
        return;
    }
    if (matches!(a.slot, ai::TURN_LEFT | ai::TURN_RIGHT | ai::UNDER)
        || with_state(ctx, |s| {
            if ctx.locally_owned() {
                s.ai.moving()
            } else {
                s.synced_moving
            }
        }) == Some(true))
        && locomotion(ctx, k, a.slot, dt)
    {
        return;
    }
    if let Some((clip, _)) = ai::action(k, a.slot) {
        play(ctx, &[clip], true)
    } else {
        ctx.close_attacks();
        if ctx.locally_owned() {
            ctx.resume_emc_at_state(1)
        }
    }
}

// Single-player motion review. No attack marks, rage, or authored hit effects.
// Use the same LMT and yaw tables as the hunt build. Do not fake actor death.
fn review(ctx: &mut MonsterContext<'_>, k: usize) {
    ctx.close_attacks();
    let present = target(ctx).is_some();
    let Some(index) = with_state(ctx, |s| s.preview) else {
        return;
    };
    let clip = if present { index } else { 0 };
    let data = &CLIPS[k][clip as usize];
    let entry = ctx.entering_action();
    if entry {
        with_state(ctx, |s| {
            s.curve = 0;
            s.clip = clip;
        });
        if present {
            forge::log::prelude::info!("em151 review variant={} clip={}", k, clip);
        }
    }
    let active = with_state(ctx, |s| s.clip).unwrap_or(0);
    if active != clip {
        ctx.restart_motion_sequence();
        return;
    }
    if !entry && ctx.locally_owned() {
        let j = (ctx.character().motion_sample() as usize).min(data.yaw.len() - 1);
        let angle = data.yaw[j];
        let d = with_state(ctx, |s| {
            let prev = s.curve;
            s.curve = angle;
            angle - prev
        })
        .unwrap_or(0);
        if d != 0 {
            ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(d as u16)))
        }
    }
    ctx.tick_motion_sequence_with(
        0,
        &[MotionSegment {
            clip,
            markers: &[],
            transition: MotionSegment::ON_END,
        }],
        |_, _| data.blend.min(4.),
        |_, _, _, _| {},
        |ctx| {
            if present {
                with_state(ctx, |s| s.preview = (index + 1) % CLIPS[k].len() as u16);
            }
            ctx.restart_motion_sequence()
        },
    );
    ctx.set_motion_speed(1.);
}
