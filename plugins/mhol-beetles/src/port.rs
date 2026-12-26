use mhgu_sdk::monster::{
    MonsterKind,
    direction::AttackDirection,
    species::{Resource, ResourceSlot},
};
pub const SPECIES: MonsterKind = MonsterKind::large(149, 0).unwrap();
pub const ICON_CODE: u32 = 60490;
pub const RESOURCES: &[Resource] = &[
    Resource {
        slot: ResourceSlot::AreaLink,
        path: c"enemy\\area_link\\em149_00",
    },
    Resource {
        slot: ResourceSlot::AreaSelect,
        path: c"enemy\\area_select\\em149_00",
    },
    Resource {
        slot: ResourceSlot::AreaEat,
        path: c"enemy\\area_eat\\em149_00",
    },
    Resource {
        slot: ResourceSlot::MapInfo,
        path: c"enemy\\map_info\\em149_00",
    },
    Resource {
        slot: ResourceSlot::Model,
        path: c"enemy\\em149\\em149_00\\mod\\em149_00",
    },
    Resource {
        slot: ResourceSlot::Motion0,
        path: c"enemy\\em149\\em149_00\\mot\\em149_00_pose",
    },
    Resource {
        slot: ResourceSlot::Body,
        path: c"enemy\\hit_data\\em149_00_bodydata",
    },
    Resource {
        slot: ResourceSlot::BaseParameters,
        path: c"enemy\\dt_base\\em149_00_dtbase",
    },
    Resource {
        slot: ResourceSlot::Tuning,
        path: c"enemy\\data\\em149_00_dttune",
    },
    Resource {
        slot: ResourceSlot::Parts,
        path: c"enemy\\dt_base\\em149_00_dtbparts",
    },
    Resource {
        slot: ResourceSlot::Carve0,
        path: c"enemy\\hagi\\hagi_s0_em149_00",
    },
    Resource {
        slot: ResourceSlot::Carve1,
        path: c"enemy\\hagi\\hagi_s1_em149_00",
    },
    Resource {
        slot: ResourceSlot::Carve2,
        path: c"enemy\\hagi\\hagi_s2_em149_00",
    },
    Resource {
        slot: ResourceSlot::Carve3,
        path: c"enemy\\hagi\\hagi_s3_em149_00",
    },
    Resource {
        slot: ResourceSlot::Carve4,
        path: c"enemy\\hagi\\hagi_s4_em149_00",
    },
    Resource {
        slot: ResourceSlot::Attack,
        path: c"enemy\\hit_data\\em149_00_attackdata",
    },
    Resource {
        slot: ResourceSlot::HitSize,
        path: c"enemy\\hit_data\\em149_00_hitsize",
    },
    Resource {
        slot: ResourceSlot::Commands,
        path: c"enemy\\em149\\em149_00\\em149_00",
    },
    Resource {slot: ResourceSlot::SoundBank, path: cr"sound\se\em\em149_00\snd_em149_00"},
    Resource {slot: ResourceSlot::EffectUnique, path: cr"effect\pel\em\em149_00u"},
];
pub const CAL_SPECIES: MonsterKind = MonsterKind::large(149, 1).unwrap();
pub const CAL_ICON_CODE: u32 = 60491;
pub const CAL_RESOURCES: &[Resource] = &[
    Resource {
        slot: ResourceSlot::AreaLink,
        path: c"enemy\\area_link\\em149_01",
    },
    Resource {
        slot: ResourceSlot::AreaSelect,
        path: c"enemy\\area_select\\em149_01",
    },
    Resource {
        slot: ResourceSlot::AreaEat,
        path: c"enemy\\area_eat\\em149_01",
    },
    Resource {
        slot: ResourceSlot::MapInfo,
        path: c"enemy\\map_info\\em149_01",
    },
    Resource {
        slot: ResourceSlot::Model,
        path: c"enemy\\em149\\em149_01\\mod\\em149_01",
    },
    Resource {
        slot: ResourceSlot::Motion0,
        path: c"enemy\\em149\\em149_01\\mot\\em149_01_pose",
    },
    Resource {
        slot: ResourceSlot::Body,
        path: c"enemy\\hit_data\\em149_01_bodydata",
    },
    Resource {
        slot: ResourceSlot::BaseParameters,
        path: c"enemy\\dt_base\\em149_01_dtbase",
    },
    Resource {
        slot: ResourceSlot::Tuning,
        path: c"enemy\\data\\em149_01_dttune",
    },
    Resource {
        slot: ResourceSlot::Parts,
        path: c"enemy\\dt_base\\em149_01_dtbparts",
    },
    Resource {
        slot: ResourceSlot::Carve0,
        path: c"enemy\\hagi\\hagi_s0_em149_01",
    },
    Resource {
        slot: ResourceSlot::Carve1,
        path: c"enemy\\hagi\\hagi_s1_em149_01",
    },
    Resource {
        slot: ResourceSlot::Carve2,
        path: c"enemy\\hagi\\hagi_s2_em149_01",
    },
    Resource {
        slot: ResourceSlot::Carve3,
        path: c"enemy\\hagi\\hagi_s3_em149_01",
    },
    Resource {
        slot: ResourceSlot::Carve4,
        path: c"enemy\\hagi\\hagi_s4_em149_01",
    },
    Resource {
        slot: ResourceSlot::Attack,
        path: c"enemy\\hit_data\\em149_01_attackdata",
    },
    Resource {
        slot: ResourceSlot::HitSize,
        path: c"enemy\\hit_data\\em149_01_hitsize",
    },
    Resource {
        slot: ResourceSlot::Commands,
        path: c"enemy\\em149\\em149_01\\em149_01",
    },
    Resource {slot: ResourceSlot::SoundBank, path: cr"sound\se\em\em149_01\snd_em149_01"},
    Resource {slot: ResourceSlot::EffectUnique, path: cr"effect\pel\em\em149_01u"},
];
pub static ATTACK_DIRECTIONS: [AttackDirection; 15] = [
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
    AttackDirection::Native,
];
pub const DEATH_END: f32 = 660.;
pub static SOUND: mhgu_sdk::sound::Bank =
    mhgu_sdk::sound::Bank::new(cr"sound\se\em\em149_00\snd_em149_00");
pub static SCARLET_SOUND: mhgu_sdk::sound::Bank =
    mhgu_sdk::sound::Bank::new(cr"sound\se\em\em149_01\snd_em149_01");
pub fn boss(k: MonsterKind) -> bool {
    k == SPECIES || k == CAL_SPECIES
}
