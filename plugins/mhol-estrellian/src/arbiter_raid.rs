// One scheduler per quest flock. Flight samples remain on GU's 60 Hz scene clock.
#[derive(Clone, Copy)]
struct Raid {
    target: usize,
    side: f32,
    flank: bool,
    cross: bool,
    lead: f32,
    speed: f32,
    retry: bool,
    lock: Option<Pos>,
    hit: bool,
    passed: bool,
    age: f32,
}
struct Hunt {
    cool: f32,
    disrupted: f32,
    breath_sent: bool,
    round: u32,
    missed: [f32; 4],
    last_hp: [i16; 4],
    healed: [f32; 4],
}
impl Hunt {
    const NEW: Self = Self {
        cool: 540.,
        disrupted: 0.,
        breath_sent: false,
        round: 0,
        missed: [0.; 4],
        last_hp: [0; 4],
        healed: [0.; 4],
    };
}
static HUNT: Shared<Hunt> = Shared::new(Hunt::NEW);
type Deliveries = [Option<(f32, Pos)>; 5];
static RETURNS: Shared<Deliveries> = Shared::new([None; 5]);
pub fn take_returns() -> Deliveries {
    RETURNS.with(core::mem::take)
}
pub fn is_ex() -> bool {
    BOSS_STATE.with(|b| b.ex_mode)
}
pub fn boss_actor() -> u32 {
    BOSS_STATE.with(|b| b.actor)
}

fn hunter_info(i: usize) -> (bool, i16) {
    let base = forge::mem::text_addr();
    unsafe {
        let mgr = *((base + 0x1885b58) as *const u32);
        if mgr == 0 {
            return (false, 0);
        }
        let at: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(base + 0x276748);
        let addr = at(mgr, i as u32);
        let Some(h) = mhgu_sdk::hunter::Hunter::from_raw(addr) else {
            return (false, 0);
        };
        (
            matches!(h.equipped_weapon(), Some(4 | 6 | 10)),
            *((addr + 5078) as *const i16),
        )
    }
}

static CARRIER_LOST: AtomicU8 = AtomicU8::new(0);
pub fn take_intercept() -> bool {
    CARRIER_LOST.swap(0, Ordering::AcqRel) != 0
}
pub fn cross_ready() -> bool {
    if HUNT.with(|h| h.disrupted > 0.) {
        return false;
    }
    let available = live_flies();
    FLY_ACTORS.with(|list| {
        let mut n = 0;
        for s in list.iter().flatten() {
            if s.mount >= 5 || !available[s.mount].is_some_and(|(a, _)| a == s.actor) {
                continue;
            }
            if s.raid.is_some() || s.order.is_some() {
                return false;
            }
            if !s.death_started
                && !s.self_terminated
                && !s.pending_hatch
                && s.cargo <= 0.
                && s.back <= 0.
                && let Some(f) = (unsafe { MonsterContext::from_raw(s.actor) })
                && f.spawn() == s.spawn
                && f.locally_owned()
                && f.current_action() == ActionId::new(3, ACT_ORBIT)
            {
                n += 1;
            }
        }
        n >= 2
    })
}
pub fn cross_active() -> bool {
    FLY_ACTORS.with(|list| {
        list.iter()
            .flatten()
            .any(|s| !s.death_started && s.raid.is_some_and(|r| r.cross && r.age <= 180.))
    })
}
fn cancel_cross() {
    FLY_ACTORS.with(|list| {
        for s in list.iter_mut().flatten() {
            if let Some(r) = s.raid.as_mut()
                && r.cross
            {
                r.age = 999.;
                r.lock = Some([0.; 3]);
            }
        }
    });
}
#[inline(never)]
pub fn tick_flock(ctx: &MonsterContext<'_>, action: ActionId, dt: f32) {
    let boss = BOSS_STATE.with(|b| *b);
    if !ctx.locally_owned() || !boss.alive || dt <= 0. {
        return;
    }
    let ex = boss.ex_mode;
    let (angry, blocked) = if ex {
        crate::arbiter::raid_mode(ctx)
    } else {
        (false, false)
    };
    let cross = ex && action == ActionId::new(3, 163);
    let boosted = ex && angry && alive_count() >= 3;
    let breath = boosted && action == ActionId::new(3, 156);
    let flank = breath && ctx.character().motion_sample() >= 183.;
    if cross && (!boosted || blocked) {
        cancel_cross();
        return;
    }
    let hunters = ctx.hunters_in_area();
    let combo = matches!(action.slot, 137 | 144 | 153 | 155 | 156 | 150);
    let mut scores = [-1.; 4];
    let round = HUNT.with(|h| {
        h.disrupted = (h.disrupted - dt).max(0.);
        if !breath {
            h.breath_sent = false;
        }
        if h.round == 0 && ex {
            h.cool = h.cool.min(360.);
        }
        for (i, pt) in hunters.into_iter().enumerate() {
            let Some(pos) = pt else {
                h.last_hp[i] = 0;
                h.healed[i] = 0.;
                continue;
            };
            let (ranged, hp) = hunter_info(i);
            if hp > h.last_hp[i] && h.last_hp[i] > 0 {
                h.healed[i] = 120.;
            }
            h.last_hp[i] = hp;
            h.healed[i] = (h.healed[i] - dt).max(0.);
            h.missed[i] = (h.missed[i] + dt).min(3600.);
            let d = distance(pos, boss.pos);
            if d >= 200.
                && d <= if cross {
                    2000.
                } else if ex {
                    3200.
                } else {
                    2500.
                }
            {
                scores[i] = h.missed[i]
                    + d * 0.1
                    + if ranged { 220. } else { 0. }
                    + if h.healed[i] > 0. { 360. } else { 0. };
            }
        }
        h.cool = (h.cool - dt).max(0.);
        if h.disrupted > 0.
            || blocked
            || action.group != 3
            || (cross && !ctx.entering_action())
            || (breath && (!flank || h.breath_sent))
            || boss.paused
            || boss.gather_active
            || matches!(action.slot, 128 | 129 | 141 | 142 | 158)
            || (!cross && h.cool > if combo && !boosted { 60. } else { 0. })
        {
            return None;
        }
        Some(h.round)
    });
    let Some(round) = round else { return };
    let count = if cross || (!flank && ex && round % 2 == 1) {
        2
    } else {
        1
    };
    let side = if round % 2 == 0 { 1. } else { -1. };
    let mut sent = 0;
    for offset in 0..10 {
        if sent >= count {
            break;
        }
        let i = (offset + round as usize) % 10;
        let Some(target) = (0..4)
            .filter(|&j| scores[j] >= 0.)
            .max_by(|&j, &k| scores[j].total_cmp(&scores[k]))
        else {
            break;
        };
        let ok = FLY_ACTORS.with(|a| {
            let Some(s) = a[i].as_mut() else { return false };
            if s.death_started
                || s.self_terminated
                || s.pending_hatch
                || s.order.is_some()
                || s.raid.is_some()
                || s.cargo > 0.
                || s.back > 0.
            {
                return false;
            }
            let roster = unsafe { *((forge::mem::text_addr() + SENEMY_PTR_OFFSET) as *const u32) };
            if roster == 0 || unsafe { *((roster + 28 + i as u32 * 4) as *const u32) } != s.actor {
                return false;
            }
            let Some(f) = (unsafe { MonsterContext::from_raw(s.actor) }) else {
                return false;
            };
            if f.spawn() != s.spawn
                || !f.locally_owned()
                || f.health().0 == 0
                || f.current_action() != ActionId::new(3, ACT_ORBIT)
            {
                return false;
            }
            let speed = ((if ex { 2200. } else { 1800. }) + (s.next_u32() % 601) as f32) / 60.;
            s.raid = Some(Raid {
                target,
                side: if sent == 0 { side } else { -side },
                flank,
                cross,
                lead: if ex {
                    36. + sent as f32 * if boosted { 48. } else { 30. }
                } else {
                    48.
                },
                speed,
                retry: ex && sent == 0 && !flank && !cross,
                lock: None,
                hit: false,
                passed: false,
                age: 0.,
            });
            true
        });
        if ok {
            sent += 1;
            if !cross && hunters.iter().flatten().count() > 1 {
                scores[target] = -1.;
            }
            HUNT.with(|h| h.missed[target] = 0.);
        }
    }
    if cross && sent != 2 {
        cancel_cross();
        return;
    }
    if sent > 0 {
        HUNT.with(|h| {
            h.round = h.round.wrapping_add(1);
            // Reserve the last second of the interval for coordination with the dragon.
            h.breath_sent = flank;
            h.cool = if boosted {
                270. + (h.round.wrapping_mul(67) % 91) as f32
            } else if ex {
                360. + (h.round.wrapping_mul(89) % 121) as f32
            } else {
                540. + (h.round.wrapping_mul(127) % 181) as f32
            };
        });
    }
}

fn stop_raid(ctx: &mut MonsterContext<'_>) {
    ctx.close_attacks();
    with_fly(ctx, |s| {
        s.raid = None;
        s.back = 42.;
        s.pursuing = true;
        s.velocity = [0.; 3];
    });
}

#[inline(never)]
fn raid_tick(ctx: &mut MonsterContext<'_>, b: BossSnapshot, dt: f32) -> bool {
    let Some((raid, cargo, back)) = with_fly(ctx, |s| (s.raid, s.cargo, s.back)) else {
        return false;
    };
    if b.gather_active {
        return false;
    }
    let pos = flight_position(ctx);
    let Some(mut r) = raid else {
        if back > 0. {
            with_fly(ctx, |s| s.back = (s.back - dt).max(0.));
        }
        if cargo <= 0. {
            return false;
        }
        let chest = [b.pos[0], b.pos[1] + 170., b.pos[2]];
        if back <= 0. && distance(pos, chest) < 360. {
            with_fly(ctx, |s| {
                RETURNS.with(|q| q[s.mount] = Some((s.cargo, pos)));
                s.cargo = 0.;
            });
            return false;
        }
        let next = flight::approach(pos, chest, 22. * dt);
        if ctx.terrain_blocks_path(pos, next) == Some(true) {
            return false;
        }
        steer(ctx, core::array::from_fn(|k| chest[k] - pos[k]), 480., dt);
        commit_flight(ctx, next);
        animate(ctx, CLIP_SPRINT, 1.1);
        return true;
    };
    if b.paused
        || (cargo > 0. && !r.hit)
        || HUNT.with(|h| h.disrupted > 0.)
        || (r.cross && (alive_count() < 3 || !b.cross))
    {
        stop_raid(ctx);
        return false;
    }
    r.age += dt;
    if r.lock.is_none() {
        let Some(mut aim) = ctx.hunters_in_area()[r.target] else {
            stop_raid(ctx);
            return false;
        };
        let d = distance(aim, b.pos);
        if d > if b.ex_mode { 3500. } else { 2800. } {
            stop_raid(ctx);
            return false;
        }
        let dx = aim[0] - b.pos[0];
        let dz = aim[2] - b.pos[2];
        let len = libm::hypotf(dx, dz).max(1.);
        let lateral = [dz / len, 0., -dx / len];
        // Flank one escape lane only. For a cross, wind up on opposite
        // sides of the boss-hunter axis, then converge through the target.
        if r.flank {
            for k in [0, 2] {
                aim[k] += lateral[k] * r.side * 320.;
            }
        }
        let delta: Pos = core::array::from_fn(|k| aim[k] - pos[k]);
        steer(ctx, delta, 540., dt);
        if r.age < r.lead {
            let side = with_fly(ctx, |s| if s.mount % 2 == 0 { 1. } else { -1. }).unwrap_or(1.);
            let radius = libm::hypotf(delta[0], delta[2]).max(1.);
            let step = if d < 650. { 13. } else { 6. } * dt * side;
            let next = if r.cross || r.flank {
                let staging = [
                    b.pos[0] + dx * 0.42 + lateral[0] * 620. * r.side,
                    aim[1] + 215.,
                    b.pos[2] + dz * 0.42 + lateral[2] * 620. * r.side,
                ];
                flight::approach(pos, staging, 32. * dt)
            } else {
                [
                    pos[0] + delta[2] / radius * step,
                    pos[1] + (aim[1] + 190. - pos[1]).clamp(-9. * dt, 9. * dt),
                    pos[2] - delta[0] / radius * step,
                ]
            };
            if ctx.terrain_blocks_path(pos, next) != Some(true) {
                commit_flight(ctx, next);
            }
            animate(ctx, CLIP_ACCEL, 1.);
            with_fly(ctx, |s| s.raid = Some(r));
            return true;
        }
        aim[1] += 15.;
        r.lock = Some(aim);
        r.age = 0.;
    }
    let goal = r.lock.unwrap_or(pos);
    let d = distance(pos, goal);
    let next = flight::approach(pos, goal, r.speed * dt);
    if r.age > 180.
        || ctx.terrain_blocks_path([pos[0], pos[1] + 90., pos[2]], [next[0], next[1] + 90., next[2]])
            == Some(true)
        || ctx
            .character()
            .floor_at([next[0], next[1] + 160., next[2]])
            .is_some_and(|y| y > next[1] + 10.)
    {
        stop_raid(ctx);
        return false;
    }
    steer(ctx, core::array::from_fn(|k| goal[k] - pos[k]), 720., dt);
    commit_flight(ctx, next);
    if d < r.speed * 10. + 90. || r.hit {
        animate(ctx, if b.ex_mode { 7 } else { 3 }, 1.25);
        if !r.hit {
            ctx.open_attack(0);
            r.hit = true;
        }
    } else {
        animate(ctx, CLIP_SPRINT, 1.3);
    }
    if distance(next, goal) < 1. {
        // Continue past the locked point. Never steer toward a moving target mid-pass.
        let denom = d.max(1.);
        let mut past: Pos = core::array::from_fn(|k| goal[k] + (goal[k] - pos[k]) / denom * 350.);
        past[1] = goal[1] + 120.;
        r.lock = Some(past);
        if r.passed || d < 0.01 {
            if r.retry && cargo <= 0. && d >= 0.01 {
                ctx.close_attacks();
                r.lock = None;
                r.lead = 36.;
                r.age = 0.;
                r.hit = false;
                r.retry = false;
                r.passed = false;
                with_fly(ctx, |s| s.raid = Some(r));
            } else {
                stop_raid(ctx);
            }
            return true;
        }
        r.passed = true;
    }
    with_fly(ctx, |s| s.raid = Some(r));
    true
}
