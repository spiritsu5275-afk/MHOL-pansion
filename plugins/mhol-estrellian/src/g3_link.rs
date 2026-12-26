use super::*;
use mhgu_sdk::monster::network::{self, Words};
const TAG:u32=0x46000000;
pub(crate) static CODEC:network::Codec=network::Codec{pack,unpack,snapshot:Some(receive)};
#[derive(Clone,Copy)]
pub struct Pose {pub pos:[f32;3],pub yaw:u16,goal:[f32;3],age:f32}
struct Link {controller:Option<u8>,area:u8,seq:u16,elapsed:f32,cursor:usize,poses:[Option<Pose>;10]}
impl Link {const fn new()->Self{Self{controller:None,area:0,seq:0,elapsed:0.,cursor:0,poses:[None;10]}}}
static LINK:Shared<Link>=Shared::new(Link::new());
pub fn clear(){LINK.with(|l|*l=Link::new());}
fn stats(ctx:&MonsterContext<'_>)->u32{
    // The ten butterfly presence bits occupy 20..29. Only send cosmetic
    // milestones in the spare bits. GU already replicates a detached tail.
    with_state(ctx,|s| {
        let missing = u32::from(s.missing);
        u32::from(s.stage) | ((s.rage_active as u32)<<2) | ((s.status_back as u32)<<3)
            | (((s.rage_timer as u32)&8191)<<4) | ((missing&7)<<17) | ((missing&24)<<27)
    }).unwrap_or(0)
}
extern "C" fn pack(ctx:&MonsterContext<'_>,act:ActionId,w:&mut Words){
    if ctx.locally_owned(){
        let clip=if act.group==3 && matches!(act.slot,129|145|148) {
            with_state(ctx,|s|{
                let clip=branch(ctx,s,act.slot);
                s.synced_clip=Some((act.slot,clip));clip
            }).unwrap_or(0)
        }else{0};
        *w=[TAG | 0xf0000,clip as u32,act.slot as u32 | (u32::from(g3_combat::transition(ctx,None))<<8),stats(ctx)];
    }
}
fn apply(ctx:&MonsterContext<'_>,word:u32){
    if word&3>2 {return}
    with_state(ctx,|s|{
        s.missing |= (((word>>17)&7) | ((word>>27)&24)) as u8;
        // A delayed pre-roar packet in the same phase must not queue another 153.
        // Accept active rage, exit and earlier stages for the next cycle normally.
        if ctx.kind()==port::CAL_SPECIES && s.stage==2 && s.doom_rage_hit && word&15==2 {
            return;
        }
        if word&3 < 2 { s.doom_rage_hit=false; }
        s.stage=(word&3) as u8;
        s.rage_active=word&4!=0;
        s.status_back=word&8!=0;
        s.rage_timer=((word>>4)&8191) as f32;
        s.rage_pending_enter=s.stage==2 && !s.rage_active && !s.status_back;
        s.rage_pending_exit=false;
        s.rage_exiting_now=false;
    });
}
extern "C" fn unpack(ctx:&MonsterContext<'_>,act:ActionId,w:&Words){
    if !ctx.locally_owned() && w[0]>>16==0x460f {
        apply(ctx,w[3]);
        g3_combat::transition(ctx,Some((w[2]>>8) as u8));
        if act.group==3 && w[2] as u8==act.slot && matches!((act.slot,w[1]),(129,0|5..=8)|(145,31|32)|(148,45|46)){
            with_state(ctx,|s|s.synced_clip=Some((act.slot,w[1] as u16)));
        }
    }
}
extern "C" fn receive(ctx:&MonsterContext<'_>,w:&Words){
    if w[0]&0xff000000==g3_combat::BODY_TAG {g3_combat::receive_body(ctx,w);return}
    if ctx.locally_owned() || w[0]&0xff000000!=TAG || ctx.network_controller().is_none(){return}
    let area=ctx.character().area();
    if (w[0]>>20)&15!=area as u32 {return}
    let seq=w[0] as u16;
    let m=((w[0]>>16)&15) as usize;
    let accepted=LINK.with(|l|{
        if l.controller!=ctx.network_controller()||l.area!=area {
            *l=Link::new(); l.area=area;l.controller=ctx.network_controller();l.seq=seq.wrapping_sub(1);
        }
        if !(1..32768).contains(&seq.wrapping_sub(l.seq)){return false}
        l.seq=seq;
        for (i,p) in l.poses.iter_mut().enumerate(){
            if w[3]&(1<<(i+20))==0{*p=None;}
        }
        if m<10 && w[3]&(1<<(20+m))!=0{
            let goal=[w[1],w[1]>>16,w[2]].map(|v|v as i16 as f32);
            let pos=l.poses[m].filter(|p|p.age<30.&&(0..3).all(|j|(goal[j]-p.pos[j]).abs()<800.)).map_or(goal,|p|p.pos);
            l.poses[m]=Some(Pose{pos,yaw:(w[2]>>16) as u16,goal,age:0.});
        }
        true
    });
    if accepted {apply(ctx,w[3]);}
}
pub fn pose(ctx:&MonsterContext<'_>)->Option<Pose>{
    let i=ctx.roster_slot()?;
    LINK.with(|l| if l.area==ctx.character().area(){l.poses[i]}else{None})
}
fn roster()->[Option<([f32;3],u16)>;10]{
    let mut result=[None;10];
    let list=unsafe{*((forge::mem::text_addr()+0x1851fe0) as *const u32)};
    if list==0{return result}
    for (i,v) in result.iter_mut().enumerate(){
        let actor=unsafe{*((list+28+4*i as u32)as *const u32)};
        if actor==0{continue}
        if let Some(c)=unsafe{MonsterContext::from_raw(actor)} && port::fly(c.kind()) && c.health().0>0 && c.current_action().group!=11 {
            let p=c.simulation_position();
            if p.iter().all(|v|v.is_finite()){*v=Some((p,c.yaw()));}
        }
    }
    result
}
pub fn advance(ctx:&MonsterContext<'_>,dt:f32){
    if ctx.network_controller().is_none(){return}
    if !ctx.locally_owned(){
        LINK.with(|l|{
            if l.area!=ctx.character().area()||l.controller!=ctx.network_controller(){*l=Link::new();return}
            for pose in &mut l.poses {
                if let Some(p)=pose {
                    p.age+=dt;
                    for j in 0..3 {p.pos[j]+=(p.goal[j]-p.pos[j])*(dt*0.27).min(1.);}
                    if p.age>42.{*pose=None;}
                }
            }
        });
        return
    }
    let Some((seq,cursor))=LINK.with(|l|{
        l.elapsed+=dt;
        if l.elapsed<1.5{return None}
        l.elapsed=(l.elapsed-1.5).min(1.5);
        l.seq=l.seq.wrapping_add(1);l.controller=None;
        Some((l.seq,l.cursor))
    }) else{return};
    let active=roster();
    let mask=active.iter().enumerate().fold(0,|acc,(i,p)|acc|((p.is_some() as u32)<<(i+20)));
    let i=(0..10).map(|n|(n+cursor)%10).find(|&j|active[j].is_some()).unwrap_or(15);
    if i==15 && seq%8!=0{return}
    LINK.with(|l|l.cursor=(i+1)%10);
    let (p,yaw)=active.get(i).copied().flatten().unwrap_or(([0.;3],0));
    let [x,y,z]=p.map(|v|v as i16 as u16 as u32);
    let head=TAG | ((ctx.character().area() as u32&15)<<20) | (i as u32)<<16 | seq as u32;
    network::send(ctx,&[head,x|(y<<16),z|((yaw as u32)<<16),mask|stats(ctx)]);
}
// GU may attach the real companion later than the first boss packet.
pub fn missing(ctx:&mut MonsterContext<'_>){
    if ctx.locally_owned()||!ctx.in_active_area()||ctx.network_controller().is_none(){return}
    let poses=LINK.with(|l|l.poses);
    if poses.iter().all(Option::is_none){return}
    let live=roster();
    for (i,pose) in poses.into_iter().enumerate(){
        let Some(p)=pose else{continue};
        if live[i].is_some(){continue}
        let ch=ctx.character();
        let Some(root)=ch.direct_joint_position(port::FLYERS[i] as u32) else {continue};
        let d=[p.pos[0]-root[0],p.pos[1]+105.-root[1],p.pos[2]-root[2]];
        if !d.iter().all(|v|v.is_finite()){continue}
        for j in 0..7{
            let id=if j==0{port::FLYERS[i] as usize}else if i<5{83+i*6+j}else{port::FLYERS[i] as usize+j};
            if let Some(addr)=ch.direct_joint_matrix_addr(id as u32){
                let xyz=(addr+48)as *mut [f32;3];
                unsafe{let old=xyz.read_unaligned();xyz.write_unaligned(core::array::from_fn(|k|old[k]+d[k]));}
            }
        }
        ctx.set_draw_group_visible(port::GROUP_FLYING_BUTTERFLIES+i as u16,true);
    }
}
