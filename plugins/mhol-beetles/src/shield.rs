use super::*;
use mhgu_sdk::monster::world::WorldAttack;
use unit::OwnedEffect;

#[derive(Default)]
pub struct Shield {
    active: bool,
    negative: bool,
    hit: Option<u32>,
    dome: OwnedEffect,
    flash: OwnedEffect,
    rays: OwnedEffect,
    startup: OwnedEffect,
}

fn center(ctx: &MonsterContext<'_>) -> Point {
    let [x, y, z] = ctx.character().position();
    let (sin, cos) = Angle::from_units(ctx.yaw()).sin_cos();
    [x - 100. * sin, y + 200., z - 100. * cos]
}

pub fn close(ctx: &MonsterContext<'_>) {
    let old = with_state(ctx, |s| core::mem::take(&mut s.shield));
    if let Some(shield) = old {
        if let Some(id) = shield.hit {
            ctx.cancel_world_attack(id)
        }
        // Dropping these handles must run outside ACTORS.
        drop(shield);
    }
}

fn follow(ctx: &MonsterContext<'_>, shield: &mut Shield) {
    let p = center(ctx);
    let yaw = ctx.yaw();
    let neg = shield.negative as usize;
    if let Some(id) = shield.hit {
        ctx.sustain_world_attack(id, p)
    }
    if !shield.dome.move_to(p, yaw) {
        shield.dome = OwnedEffect::emit_from(effects(ctx), 64 + neg, Anchor::World(p, yaw));
        if !shield.dome.active() {
            fx(ctx, 64 + neg, p, yaw)
        }
    }
}

pub fn tick(ctx: &MonsterContext<'_>, a: ActionId, _dt: f32, reset: bool) {
    if !with_state(ctx, |s| {
        s.shield.active || s.shield.rays.active() || s.shield.flash.active() || s.shield.startup.active()
    })
    .unwrap_or(false)
    {
        return;
    }
    if reset || a.group != 3 || !matches!(a.slot, 162 | 226) || !ctx.in_active_area() {
        close(ctx);
        return;
    }
    let Some(mut shield) = with_state(ctx, |s| core::mem::take(&mut s.shield)) else {
        return;
    };
    shield.startup.move_to(center(ctx), ctx.yaw());
    if shield.active {
        follow(ctx, &mut shield);
    } else {
        let head = ctx
            .character()
            .joint_position(10)
            .unwrap_or_else(|| center(ctx));
        shield.rays.move_to(head,ctx.yaw());
        shield.flash.move_to(head, ctx.yaw());
    }
    drop(with_state(ctx, |s| {
        core::mem::replace(&mut s.shield, shield)
    }));
}

pub fn marker(ctx: &mut MonsterContext<'_>, sample: u32, angry: bool) {
    let negative = ctx.current_action().slot == 226;
    if !ctx.in_active_area() || ctx.health().0 == 0 {
        return;
    }
    match sample {
        17 | 81 => {
            let head = ctx
                .character()
                .joint_position(10)
                .unwrap_or_else(|| center(ctx));
            let yaw = ctx.yaw();
            let route = 62 + negative as usize;
            let rays = OwnedEffect::emit_from(effects(ctx),106,Anchor::World(head,yaw));
            drop(with_state(ctx,|s|core::mem::replace(&mut s.shield.rays,rays)));
            let flash = OwnedEffect::emit_from(effects(ctx), route, Anchor::World(head, yaw));
            if !flash.active() {
                fx(ctx, route, head, yaw)
            }
            drop(with_state(ctx, |s| {
                core::mem::replace(&mut s.shield.flash, flash)
            }));
        }
        101 => {
            // ShellStar is a parent with a one-second delay in the source XML.
            let route = 24 - negative as usize;
            let start =
                OwnedEffect::emit_from(effects(ctx), route, Anchor::World(center(ctx), ctx.yaw()));
            if !start.active() {
                fx(ctx, route, center(ctx), ctx.yaw());
            }
            drop(with_state(ctx, |s| {
                core::mem::replace(&mut s.shield.startup, start)
            }));
        }
        30 => crate::sound_bank(ctx).play_monster(ctx, 21),
        32 if !negative => crate::sound_bank(ctx).play_monster(ctx, 23),
        95 if negative => crate::sound_bank(ctx).play_monster(ctx, 5),
        153 => crate::sound_bank(ctx).play_monster(ctx, 7),
        155 => {
            if !negative {
                crate::sound_bank(ctx).play_monster(ctx, 5)
            }
            crate::sound_bank(ctx).play_monster(ctx, 22);
        }
        172 => {
            if with_state(ctx, |s| s.shield.active) != Some(false) {
                return;
            }
            let startup =
                with_state(ctx, |s| core::mem::take(&mut s.shield.startup)).unwrap_or_default();
            close(ctx);

            // A single native serial survives through the OL active window. GU
            // tracks contacts independently for each hunter entering late.
            let hit = ctx.spawn_world_attack(&WorldAttack {
                row: if negative { 15 } else { 12 },
                yaw: ctx.yaw(),
                position: center(ctx),
                scale: 1.,
                delay: 0.,
                elapsed: 0.,
                damage_flags: 0,
            });
            let mut shield = Shield {
                startup,
                active: true,
                negative,
                hit,
                ..Shield::default()
            };
            follow(ctx, &mut shield);
            drop(with_state(ctx, |s| {
                core::mem::replace(&mut s.shield, shield)
            }));
        }
        174 => spheres::command(ctx, negative, angry),
        348 => {
            close(ctx);
            if angry {
                spheres::command(ctx, !negative, false);
            }
        }
        264 => crate::sound_bank(ctx).play_monster(ctx, 15),
        311 if !negative => crate::sound_bank(ctx).play_monster(ctx, 25),
        327 if negative => crate::sound_bank(ctx).play_monster(ctx, 25),
        _ => {}
    }
}
