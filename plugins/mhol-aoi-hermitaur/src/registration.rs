static HOOKS: behavior::BehaviorHooks = behavior::BehaviorHooks {
    on_spawn: Some(spawned),
    on_action_request: Some(choose_action),
    on_action_tick: Some(tick),
    on_event: None,
    ..behavior::BehaviorHooks::EMPTY
};

static AILMENTS: ailments::AilmentRules = ailments::AilmentRules {
    buildup: None,
    base_thresholds: false,
    allow_ground_hold: true,
    allow_capture: true,
    first_poison_tick: 0,
    hold_poison_threshold: false,
    on_reaction_enter: None,
};

fn maintain_recognition(ctx: &MonsterContext<'_>, slot: u8) {
    let actor = ctx.actor_address();
    unsafe {
        let status = ((actor + 5160) as *const u32).read();
        let remaining = ((status + 712 + u32::from(slot) * 4) as *const f32).read();
        if remaining > 60. || ((actor + 30184) as *const u32).read() == 0 {
            return;
        }
        let base = forge::mem::text_addr();
        let row: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(base + 0x71304);
        let renew: unsafe extern "C" fn(u32, u32) = core::mem::transmute(base + 0xc4194);
        if row(actor) != 0 {
            renew(actor, u32::from(slot));
        }
    }
}

fn refresh_engagement(ctx: &mut MonsterContext<'_>) {
    if !ctx.locally_owned() || ctx.health().0 == 0 {
        return;
    }
    let area = ctx.character().area();
    let detected = ctx.detected_hunters();
    let hunters = ctx.hunters_in_area();
    let Some(slot) = hunters.iter().position(Option::is_some) else {
        with_state(ctx, |s| s.engaged_area = None);
        return;
    };
    for (i, hunter) in hunters.iter().enumerate() {
        if detected & (1 << i) != 0 && hunter.is_some() {
            maintain_recognition(ctx, i as u8);
        }
    }
    if ctx.primary_target_position().is_none() {
        ctx.track_hunter(slot as u8);
    }
    let battle_phase = unsafe {
        let status = *((ctx.actor_address() + 0x1428) as *const u32);
        if status != 0 {
            *((status + 0x2c0) as *const u32)
        } else {
            0
        }
    };
    let need_engage = detected == 0
        || battle_phase != 1
        || with_state(ctx, |s| s.engaged_area != Some(area)) == Some(true);
    if need_engage {
        ctx.track_hunter(slot as u8);
        ctx.engage_hunter(slot as u8);
    }
    if detected != 0 || ctx.detected_hunters() != 0 {
        with_state(ctx, |s| s.engaged_area = Some(area));
    }
}

fn live_target(
    ctx: &MonsterContext<'_>,
    hunters: &[Option<[f32; 3]>; 4],
) -> Option<(usize, [f32; 3])> {
    let p = ctx.character().position();
    let primary=with_state(ctx,|s|s.hate.preferred(hunters)).flatten().or_else(||ctx.primary_hunter().map(usize::from));
    hunters
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let point = (*v)?;
            point.iter().all(|x| x.is_finite()).then_some((i, point))
        })
        .min_by(|(i, a), (j, b)| {
            let score = |slot, pt: [f32; 3]| {
                if Some(slot) == primary {
                    -1.
                } else {
                    libm::hypotf(pt[0] - p[0], pt[2] - p[2])
                }
            };
            score(*i, *a).total_cmp(&score(*j, *b))
        })
}

fn target(ctx: &MonsterContext<'_>) -> Option<(Angle, i16, f32)> {
    let (_, [x, _, z]) = live_target(ctx, &ctx.hunters_in_area())?;
    let [px, _, pz] = ctx.simulation_position();
    let bearing = Bearing::between_xz((px, pz), (x, z));
    let delta = Angle::from_units(ctx.yaw()).delta_to(bearing.yaw);
    Some((bearing.yaw, delta, bearing.distance))
}

fn steer(ctx: &mut MonsterContext<'_>, target: Angle, units: f32) {
    let delta = scene_frames().min(3.);
    ctx.set_yaw(Angle::from_units(ctx.yaw()).step_toward(target, (units * delta) as u16));
}

static SPECIES0: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..species::SpeciesDefinition::custom(
        port::SPECIES0,
        port::RESOURCES0,
        species::SpeciesName::Localized([
            Some(c"武鐮蟹"),
            Some(c"Knight Ceanataur"),
            Some(c"Knight Ceanataur"),
            Some(c"Knight Ceanataur"),
            Some(c"Knight Ceanataur"),
            Some(c"Knight Ceanataur"),
            Some(c"Knight Ceanataur"),
            Some(c"武鐮蟹"),
            Some(c"武镰蟹"),
        ]),
        species::SpeciesIcon::Texture {
            code: port::ICON_CODE0 as u32,
            path: c"GUI\\mhol\\species\\em151_00",
        },
    )
};

static SPECIES1: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..species::SpeciesDefinition::custom(
        port::SPECIES1,
        port::RESOURCES1,
        species::SpeciesName::Localized([
            Some(c"劍豪鐮蟹"),
            Some(c"Swordmaster Ceanataur"),
            Some(c"Swordmaster Ceanataur"),
            Some(c"Swordmaster Ceanataur"),
            Some(c"Swordmaster Ceanataur"),
            Some(c"Swordmaster Ceanataur"),
            Some(c"Swordmaster Ceanataur"),
            Some(c"劍豪鐮蟹"),
            Some(c"剑豪镰蟹"),
        ]),
        species::SpeciesIcon::Texture {
            code: port::ICON_CODE1 as u32,
            path: c"GUI\\mhol\\species\\em151_01",
        },
    )
};

static SPECIES2: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..species::SpeciesDefinition::custom(
        port::SPECIES2,
        port::RESOURCES2,
        species::SpeciesName::Localized([
            Some(c"葵盾蟹"),
            Some(c"Gonngenn Hermitaur"),
            Some(c"Gonngenn Hermitaur"),
            Some(c"Gonngenn Hermitaur"),
            Some(c"Gonngenn Hermitaur"),
            Some(c"Gonngenn Hermitaur"),
            Some(c"Gonngenn Hermitaur"),
            Some(c"葵盾蟹"),
            Some(c"葵盾蟹"),
        ]),
        species::SpeciesIcon::Texture {
            code: port::ICON_CODE2 as u32,
            path: c"GUI\\mhol\\species\\em151_02",
        },
    )
};

const AOI_ONLY: bool = option_env!("EM151_AOI_ONLY").is_some();
const CEANATAUR_ONLY: bool = option_env!("EM151_CEANATAUR_ONLY").is_some();

static DEFINITION: mhgu_sdk::monster::MonsterDefinition = mhgu_sdk::monster::MonsterDefinition {
    entities: if AOI_ONLY {
        &[mhgu_sdk::monster::MonsterEntity {
            hooks: Some(&HOOKS),
            ailments: Some(&AILMENTS),
            replication: Some(mhgu_sdk::monster::Replication::Native(&link::CODEC)),
            ..mhgu_sdk::monster::MonsterEntity::new(&SPECIES2)
        }]
    } else if CEANATAUR_ONLY {
        &[
            mhgu_sdk::monster::MonsterEntity {
                hooks: Some(&HOOKS),
                ailments: Some(&AILMENTS),
                replication: Some(mhgu_sdk::monster::Replication::Native(&link::CODEC)),
                ..mhgu_sdk::monster::MonsterEntity::new(&SPECIES0)
            },
            mhgu_sdk::monster::MonsterEntity {
                hooks: Some(&HOOKS),
                ailments: Some(&AILMENTS),
                replication: Some(mhgu_sdk::monster::Replication::Native(&link::CODEC)),
                ..mhgu_sdk::monster::MonsterEntity::new(&SPECIES1)
            },
        ]
    } else {
        &[
            mhgu_sdk::monster::MonsterEntity {
                hooks: Some(&HOOKS),
                ailments: Some(&AILMENTS),
                replication: Some(mhgu_sdk::monster::Replication::Native(&link::CODEC)),
                ..mhgu_sdk::monster::MonsterEntity::new(&SPECIES0)
            },
            mhgu_sdk::monster::MonsterEntity {
                hooks: Some(&HOOKS),
                ailments: Some(&AILMENTS),
                replication: Some(mhgu_sdk::monster::Replication::Native(&link::CODEC)),
                ..mhgu_sdk::monster::MonsterEntity::new(&SPECIES1)
            },
            mhgu_sdk::monster::MonsterEntity {
                hooks: Some(&HOOKS),
                ailments: Some(&AILMENTS),
                replication: Some(mhgu_sdk::monster::Replication::Native(&link::CODEC)),
                ..mhgu_sdk::monster::MonsterEntity::new(&SPECIES2)
            },
        ]
    },
    ..mhgu_sdk::monster::MonsterDefinition::DEFAULT
};
