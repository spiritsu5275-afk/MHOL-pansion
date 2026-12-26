//! OL 12100031/32: thirty second charges. 12100037 is neutral.
use super::*;
use mhgu_sdk::hunter::Hunter;
use unit::OwnedEffect;

#[derive(Default)]
pub struct Status {
    actor: u32,
    slot: usize,
    last: Option<f32>,
    route: usize,
    refresh: f32,
    effect: OwnedEffect,
}
pub fn apply(ctx: &MonsterContext<'_>, h: &mut hit::HunterHit<'_>, power: u16) {
    // The SDK's confirmed hit reports GU power rather than an OL attack ID.
    // ol_attacks.py reserves these values for charged hits only.
    let sign = match power {
        40 | 31 | 11 => 1,
        16 | 19 | 1 => -1,
        _ => return,
    };
    let p = h.hunter_position();
    let Some((slot, _)) = ctx
        .hunters_in_area()
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((i, spheres::dist((*v)?, p))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return;
    };
    let address = h.hunter().actor_address();
    let old = with_state(ctx, |s| {
        let old = s.charge[slot].0;
        let neutral = old == -sign || old == 2;
        s.charge[slot] = (if neutral { 2 } else { sign }, 1800.);
        if s.status.actor != address {
            s.status.last = None;
        }
        s.status.actor = address;
        s.status.slot = slot;
        old
    })
    .unwrap_or(0);
    // Only adapt this monster's pending thunderblight. No persistent changes
    // to armor or equipment, including when a quest is interrupted.
    if h.thunder() > 0 {
        let resist = h.thunder_resist().saturating_sub(match old {
            1 => 5,
            -1 | 2 => 10,
            _ => 0,
        });
        h.set_thunder(match resist {
            ..10 => 41,
            10..20 => 1,
            _ => 0,
        });
    }
    if old == -sign {
        // Negative arriving second already carries native paralysis.
        // Positive arriving second triggers 12100036 -> 60009 (stun).
        if sign > 0 {
            h.set_stun(h.stun().saturating_add(100));
        }
        fx(ctx, 30, p, 0);
    }
}
pub fn update(ctx: &MonsterContext<'_>, dt: f32, reset: bool) {
    let Some((mut status, sign)) = with_state(ctx, |s| {
        if reset {
            s.charge = [(0, 0.); 4];
        }
        for v in &mut s.charge {
            v.1 -= dt;
            if v.1 <= 0. {
                *v = (0, 0.);
            }
        }
        let sign = s.charge[s.status.slot].0;
        (s.status.actor != 0).then(|| (core::mem::take(&mut s.status), sign))
    })
    .flatten() else {
        return;
    };
    if sign == 0 {
        return;
    }
    let Some(h) = (unsafe { Hunter::local() }).filter(|h| h.actor_address() == status.actor) else {
        return;
    };
    let actor = h.actor_address();
    // GU 1.4 current HP and current stamina. Limit only gradual natural
    // recovery. Never change the cap, evasion costs or large item restores.
    let (hp, mut value) = unsafe {
        (
            *((actor + 5078) as *const i16),
            *((actor + 5088) as *const f32),
        )
    };
    if hp <= 0 {
        with_state(ctx, |s| s.charge[status.slot] = (0, 0.));
        return;
    }
    if matches!(sign, 1 | 2)
        && dt > 0.
        && let Some(last) = status.last
    {
        let delta = value - last;
        if last >= 0. && delta > 0. && delta <= dt * 1.5 {
            value = last + delta * 0.7;
            unsafe {
                *((actor + 5088) as *mut f32) = value;
            }
        }
    }
    status.last = Some(value);
    let route = if sign == 1 { 94 } else { 95 };
    if sign == 2 || !ctx.in_active_area() {
        status.effect = OwnedEffect::default();
    } else {
        let mut p = h.character().position();
        p[1] += 95.;
        status.refresh -= dt;
        if route != status.route
            || status.refresh <= 0.
            || !status.effect.move_to(p, h.target_yaw())
        {
            status.effect =
                OwnedEffect::emit_from(effects(ctx), route, Anchor::World(p, h.target_yaw()));
            status.route = route;
            status.refresh = 120.;
        }
    }
    drop(with_state(ctx, |s| {
        core::mem::replace(&mut s.status, status)
    }));
}
