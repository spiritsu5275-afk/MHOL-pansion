use super::*;
use mhgu_sdk::sound::Bank;
include!("cues.rs");
static BANKS: [Bank; 3] = [
    Bank::new(c"sound\\se\\em\\em151_00\\snd_em151_00"),
    Bank::new(c"sound\\se\\em\\em151_01\\snd_em151_01"),
    Bank::new(c"sound\\se\\em\\em151_02\\snd_em151_02"),
];
#[derive(Default)]
pub struct Cursor {
    clip: Option<u16>,
    sample: f32,
}
#[inline(never)]
pub fn advance(ctx: &MonsterContext<'_>, clip: u16, start: bool) {
    if option_env!("EM151_REVIEW").is_some() {
        return;
    }
    let k = kind(ctx);
    let sample = if start {
        0.
    } else {
        ctx.character().motion_sample()
    };
    if !sample.is_finite() {
        return;
    }
    let prev = with_state(ctx, |s| {
        let prev = if start || s.audio.clip != Some(clip) || sample + 1. < s.audio.sample {
            -1.
        } else {
            s.audio.sample
        };
        s.audio = Cursor {
            clip: Some(clip),
            sample: sample.max(prev),
        };
        prev
    })
    .unwrap_or(sample);
    if prev >= sample {
        return;
    }
    let track = CUES[k][clip as usize];
    for &(at, id) in track {
        if at as f32 > sample {
            break;
        }
        if at as f32 > prev {
            BANKS[k].play_monster_at(ctx, id, ctx.simulation_position());
        }
    }
}
pub fn play_cue(ctx: &MonsterContext<'_>, id: u8, pos: [f32; 3]) {
    if option_env!("EM151_REVIEW").is_none() {
        BANKS[kind(ctx)].play_monster_at(ctx, id, pos);
    }
}
pub fn preload(ctx: &MonsterContext<'_>) {
    if option_env!("EM151_REVIEW").is_none() {
        unsafe { BANKS[kind(ctx)].preload() }
    }
}
