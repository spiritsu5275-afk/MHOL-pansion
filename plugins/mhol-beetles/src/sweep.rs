use super::*;
use unit::OwnedEffect;

#[derive(Default)]
pub struct Sweep {
    pub(super) clip: u16,
    hit: bool,
    light: OwnedEffect,
    sparks_until: u32,
}

pub fn close(ctx: &mut MonsterContext<'_>) {
    if let Some(old) = with_state(ctx, |s| core::mem::take(&mut s.sweep)) {
        if old.hit {
            ctx.close_attacks();
        }
        drop(old);
    }
}

pub fn marker(ctx: &mut MonsterContext<'_>, clip: u16, t: u32) {
    if !ctx.in_active_area() || ctx.health().0 == 0 {
        return;
    }
    let combo = clip == 33;
    let empowered = if combo {
        ctx.current_action().slot == 243
    } else {
        enraged(ctx)
    };
    if empowered && ((combo && matches!(t, 90 | 140)) || (!combo && t == 75)) {
        spheres::slash(ctx, combo, t);
    }
    let cue = match (combo, t) {
        (_, 2) => 10,
        (false, 17 | 66) | (true, 6 | 119) => 25,
        (false, 21) => 26,
        (true, 50) => 27,
        (true, 72) => 28,
        (true, 78 | 126) => 5,
        (true, 87) => 29,
        (false, 68) | (true, 81 | 132) => {
            crate::sound_bank(ctx).play_monster(ctx, 22);
            15
        }
        _ => 0,
    };
    if cue != 0 {
        crate::sound_bank(ctx).play_monster(ctx, cue);
    }
    let species = red(ctx) as usize;
    if matches!((clip,t),(36,33)|(49,36)|(33,84|132)) {
        let (x,z)=if combo {(0.,250.)} else if species==1 {(-200.,100.)} else {(0.,200.)};
        let route=if combo {81+species} else {66+species};
        // Only the two hot spark layers follow the horn. Delayed rubbing
        // and dust live at the separate MH_ROOT event, never on the horn.
        let mask=0b110;
        let p=ground(ctx,x,z);
        let bank=effects(ctx);
        unsafe {bank.emit_layers(route,Anchor::World(p,ctx.yaw()),!mask,|_,_|{});}
        let sparkle=if let Some(tip)=cannon::tip(ctx) {
            OwnedEffect::emit_masked(bank,route,Anchor::World(tip,ctx.yaw()),mask)
        } else {OwnedEffect::default()};
        drop(with_state(ctx,|s|{
            s.sweep.clip=clip;
            s.sweep.sparks_until=if combo {t+13} else {t+46};
            core::mem::replace(&mut s.sweep.light,sparkle)
        }));
    }
    if matches!((clip,t),(36|49,68|81)|(33,84|132)) {
        let z=if combo && t==84 {600.}else{200.};
        fx(ctx,72,ground(ctx,0.,z),ctx.yaw());
    }
    match (clip,t) {
        (36,72)|(33,89)|(49,75|78) if clip!=49 || t==if empowered{75}else{78}=>{
            ctx.open_attack(16-species as u16+combo as u16);
            with_state(ctx,|s|{s.sweep.clip=clip;s.sweep.hit=true;});
        }
        (36,114)|(49,105)|(33,168)=>close(ctx),
        _=>{}
    }
    // The two halves of route 68/69 share a single outward-moving front.
    // Freeze each release at its own projected world transform.
    let (x,z,degrees)=match (clip,t) {
        (36,74)=>(0.,0.,140),
        (49,78)=>(0.,0.,45),
        (33,90)=>(0.,300.,-45),
        (33,140)=>(100.,400.,60),
        _=>return,
    };
    let angle=ctx.yaw().wrapping_add(((degrees*65536)/360) as u16);
    let p=ground(ctx,x,z);
    fx(ctx,68+species,p,angle);
    fx(ctx,70+species,p,angle);
}

fn ground(ctx:&MonsterContext<'_>,x:f32,z:f32)->Point {
    let [a,b,c]=ctx.character().position();
    let (sn,cs)=Angle::from_units(ctx.yaw()).sin_cos();
    let mut p=[a+x*cs+z*sn,b,c+z*cs-x*sn];
    p[1]=projected_floor(ctx,p)+5.;
    p
}

pub fn follow(ctx:&MonsterContext<'_>,_dt:f32,sample:f32){
    let Some(v)=with_state(ctx,|s|{
        s.sweep.light.active().then(||(core::mem::take(&mut s.sweep.light),s.sweep.sparks_until))
    }).flatten() else {return;};
    if sample<v.1 as f32 && cannon::tip(ctx).is_some_and(|p|v.0.move_to(p,ctx.yaw())){
        with_state(ctx,|s|s.sweep.light=v.0);
    }
}
