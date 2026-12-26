// GU rebuilds the hair and face group bitmaps together. Extended helms have
// no native per-hairstyle XFS. Narrow just the hair bitmap after GU rebuilds it.
const MASK: [[u16;30];6] = include!("hair_mask.in");
const UPDATE: u32 = 0x28715c;

#[forge::hook(offset = 0x28715c)]
unsafe fn visibility(actor: u32) {
    original!(actor);
    let read = |p:u32| unsafe { (p as *const u32).read_unaligned() };
    if actor == 0 || unsafe { ((actor+5068) as *const u8).read() } & 8 != 0 { return; }
    let helm = read(actor + 0x2384 + 4*4);
    let hair = read(actor + 0x2384 + 5*4);
    if helm == 0 || hair == 0 || read(helm+0xf0)==0 || read(actor+0x2464)&16 != 0 {return;}
    let model=read(helm+0x1380);
    if !(60010..=60021).contains(&model) {return;}
    let vt=read(actor);
    if vt==0 || read(vt+356)==0 {return;}
    let gender:unsafe extern "C" fn(u32)->u32 = unsafe {core::mem::transmute(read(vt+356))};
    let mask=match unsafe { gender(actor) } {
        0=>0xffff,
        1=>{
            let row=(model-60010) as usize;
            let style=read(hair+0x1380) as usize;
            let Some(&bits)=MASK[row/4*2+row%2].get(style) else {return};
            u32::from(bits)
        }
        _=>return,
    };
    unsafe { ((hair+0x110) as *mut u32).write_unaligned(read(hair+0x110)&!mask); }
}
pub fn install() {
    let base=forge::mem::text_addr();
    let p=(base+UPDATE) as *const u32;
    let ok = unsafe {
        let w0 = p.read();
        let w1 = p.add(1).read();
        (w0 == 0xe92d41f0 && w1 == 0xe3a01004) || w0 == 0xe51ff004
    };
    if ok {
        forge::install_hook!(base,visibility);
    }else{
        forge::log::prelude::error!("estrellian: unsupported hair visibility function");
    }
}
