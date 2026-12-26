use super::gear_fx as fx;
use super::*;
use core::ffi::c_void;
use mhgu_sdk::{
    combat::collision::hurt::HurtScene,
    equipment::{EquipmentManager, EquipmentTarget, InstanceHandle, ParamView, traits::*},
    hunter::Hunter,
};
// GU 1.4 cEquip armor lookup (0x13f03c..0x13f05c):
// - 0-mhgu-sdk hooks 0x13f03c (8 bytes, resumes at 0x13f044)
// - em149 hooks 0x13f044 (8 bytes, forwards non-matches to 0x13f054)
// - estrellian hooks 0x13f054 (8 bytes, resumes at 0x13f05c)
// Keep S series IDs in inventory and promote Lv2 (level == 1) to paired R:
// - Electric Beetle: 1360 (Blade S) -> 1362 (Blade R), 1361 (Gunner S) -> 1363 (Gunner R)
// - Scarlet Beetle:  1364 (Blade S) -> 1366 (Blade R), 1365 (Gunner S) -> 1367 (Gunner R)
const LOOKUP: u32 = 0x13f044;
const NEXT: u32 = 0x13f054;
const CALL_BASE: u32 = 0x13f05c;
const FIRST_BLUE_S: u32 = 60030;
const FIRST_RED_S: u32 = 60034;

extern "C" fn resume_next() -> u32 {
    forge::mem::text_addr() + NEXT
}
extern "C" fn resume_call() -> u32 {
    forge::mem::text_addr() + CALL_BASE
}

#[unsafe(naked)]
unsafe extern "C" fn resolve() {
    core::arch::naked_asm!(
        // Entry from 0x13f03c..0x13f044:
        //   r0 = equip_data, r1 = record, r2 = *(u16*)(r1 + 4), r3 = r2 & 0x1f
        "sub ip, r3, #1",
        "cmp ip, #23",
        "movhi r0, #0",
        "bxhi lr",
        "cmp r3, #5",
        "bhi 2f",
        "ubfx ip, r2, #5, #5",
        "cmp ip, #1",
        "bne 2f",
        "cmp r0, #0",
        "beq 2f",
        "ldrh ip, [r1, #6]",
        // Check Electric Beetle S (1360, 1361)
        "movw r2, #{first_blue}",
        "sub r2, ip, r2",
        "cmp r2, #1",
        "bls 1f",
        // Check Scarlet Beetle S (1364, 1365)
        "movw r2, #{first_red}",
        "sub r2, ip, r2",
        "cmp r2, #1",
        "bhi 2f",
        "1:",
        // Fall back to S if the R catalog is absent.
        "ldr r2, [r0, #60]",
        "cmp r2, #0",
        "beq 2f",
        "ldr r2, [r2, #100]",
        "subs r2, r2, #2",
        "blo 2f",
        "cmp r2, ip",
        "bls 2f",
        "add r2, ip, #2",
        "mov r1, r3",
        "push {{r0-r3, ip, lr}}",
        "bl {resume_call}",
        "str r0, [sp, #16]",
        "pop {{r0-r3, ip, lr}}",
        "bx ip",
        "2:",
        "push {{r0-r3, ip, lr}}",
        "bl {resume_next}",
        "str r0, [sp, #16]",
        "pop {{r0-r3, ip, lr}}",
        "bx ip",
        first_blue = const FIRST_BLUE_S,
        first_red = const FIRST_RED_S,
        resume_call = sym resume_call,
        resume_next = sym resume_next,
    )
}

fn get<T: Copy>(a: u32) -> T {
    unsafe { (a as *const T).read_unaligned() }
}
fn local(h: u32) -> bool {
    h != 0 && unsafe { Hunter::local().is_some_and(|x| x.actor_address() == h) }
}
fn mask(h: u32, red: bool) -> u32 {
    if h == 0 || get::<u8>(h + 5068) & 8 != 0 {
        return 0;
    }
    let e = get::<u32>(h + 5060);
    if e == 0 {
        return 0;
    }
    let s_pair = if red { 60034 } else { 60030 };
    let r_pair = s_pair + 2;
    let mut bits = 0;
    for i in 0..5 {
        let p = e + 68 + 44 * i;
        let flags = get::<u16>(p + 4);
        if flags & 31 != i as u16 + 1 {
            continue;
        }
        let id = get::<u16>(p + 6) & !1;
        let lv = (flags >> 5) & 31;
        if id == r_pair || (id == s_pair && lv == 1) {
            bits |= 1 << i;
        }
    }
    bits
}

use mhgu_sdk::{
    equipment::effects::{EffectTemplate, PartUpdateContext},
    weapon::{EquippedWeapon, style::action},
};
use unit::OwnedEffect;
const THUNDER: u32 = 0x200;
const DRAGON: u32 = 0x80;
const CHORD: u32 = 0x0c000000;
const BLUE_SPARK_MASK: u32 = (1 << 3) | (1 << 4);
const RED_SPARK_MASK: u32 = (1 << 2) | (1 << 3);
const BLUE_REFRESH: f32 = 180.;
const RED_REFRESH: f32 = 300.;
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Off,
    Blue,
    Red,
    Twin,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Set {
    mode: Mode,
    leader: u32,
    four: bool,
}
impl Set {
    fn read(h: u32) -> Self {
        let b = mask(h, false);
        let r = mask(h, true);
        let (mode, bits) = match (b.count_ones() >= 2, r.count_ones() >= 2) {
            (true, true) => (Mode::Twin, b | r),
            (true, false) => (Mode::Blue, b),
            (false, true) => (Mode::Red, r),
            _ => return Self::default(),
        };
        Self {
            mode,
            leader: bits.trailing_zeros(),
            four: mode != Mode::Twin && bits.count_ones() >= 4,
        }
    }
    fn cost(self) -> u32 {
        if self.mode == Mode::Twin {
            20000
        } else if self.four {
            5000
        } else {
            6000
        }
    }
    fn speed(self) -> f32 {
        match self.mode {
            Mode::Twin => 1.1,
            Mode::Blue if self.four => 1.08,
            Mode::Blue => 1.05,
            _ => 1.,
        }
    }
    fn element(self) -> i32 {
        if self.four || self.mode == Mode::Twin {
            110
        } else {
            105
        }
    }
    fn accepts(self, id: u32) -> bool {
        matches!(
            (self.mode, id),
            (Mode::Blue | Mode::Twin, 3) | (Mode::Red | Mode::Twin, 4)
        )
    }
}
struct Bolt {
    pos: Point,
    yaw: u16,
    area: u8,
    left: f32,
    set: Set,
    panel: u32,
    fixed: u32,
    orb: OwnedEffect,
    second: OwnedEffect,
}
#[derive(Default)]
struct Aura {
    effect: OwnedEffect,
    route: usize,
    mask: u32,
    refresh: f32,
}
impl Aura {
    fn clear(&mut self) {
        self.effect = OwnedEffect::default();
        self.route = 0;
        self.mask = 0;
        self.refresh = 0.;
    }
    fn maintain(
        &mut self,
        route: usize,
        mask: u32,
        scale: f32,
        period: f32,
        pos: Point,
        yaw: u16,
        dt: f32,
    ) {
        self.refresh -= dt;
        if self.route != route
            || self.mask != mask
            || self.refresh <= 0.
            || !self.effect.move_to(pos, yaw)
        {
            let anchor = Anchor::ScaledWorld {
                position: pos,
                angles: [0, yaw, 0],
                scale,
            };
            self.effect = OwnedEffect::emit_masked(&FX, route, anchor, mask);
            self.route = route;
            self.mask = mask;
            self.refresh = period;
        }
    }
}
#[derive(Default)]
struct Charge {
    key: [u32; 3],
    set: Set,
    units: u32,
    last: Option<(u32, u32, u16, u16)>,
    panel: u32,
    down: bool,
    remaining: f32,
    roll: u32,
    shell_remainder: u32,
    rate: Option<(f32, f32)>,
    sync_pending: bool,
    aura_area: u8,
    ready_fx: [Aura; 2],
    buff_fx: [Aura; 2],
    bolts: alloc::vec::Vec<Bolt>,
}
static STATE: Shared<Option<Charge>> = Shared::new(None);
fn key(h: u32) -> [u32; 3] {
    let m = get::<u32>(forge::mem::text_addr() + 0x188ad90);
    [h, get(h + 5060), if m != 0 { get(m + 164) } else { 0 }]
}
fn attr(h: u32, field: u32) -> u32 {
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x27c708) };
    unsafe { f(h, field) }
}
fn panel(h: u32, id: u32) -> u32 {
    for k in 0..2 {
        if attr(h, 17 + k) == id {
            let live = attr(h, 19 + k) as i16;
            let val = if live > 0 {
                live
            } else {
                attr(h, 2 + k) as i16
            };
            return (val.max(0) as u32).min(1000);
        }
    }
    0
}
// GU 1.4 0x27b9c8 recomputes cEquip live stats (calc+826..838) via 0xe1fe4 every
// frame. Never touch h+0x13cc (commands_enabled); only commit live calc values
// into cached calc+796..802 via 0xe6890 when calc has populated stats.
fn sync_stats(h: u32) {
    if h == 0 {
        return;
    }
    let e = get::<u32>(h + 5060);
    if e == 0 {
        return;
    }
    let calc = e + 4;
    if get::<u16>(calc + 826) == 0 {
        return;
    }
    let commit: unsafe extern "C" fn(u32, u32) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0xe6890) };
    unsafe { commit(calc, h) };
}
fn zone(actor: u32, row: u32) -> [u32; 2] {
    if actor == 0 || row == 0 {
        return [0, 0];
    }
    let read: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0xbab60) };
    let z = unsafe { read(actor, get::<u8>(row + 6) as u32) };
    if z == 0 {
        return [0, 0];
    }
    [get::<u8>(z + 5) as u32, get::<u8>(z + 7) as u32]
}
fn charge(state: &mut Option<Charge>, h: u32, set: Set) -> (&mut Charge, Option<Charge>) {
    let k = key(h);
    let mut old = None;
    if state.as_ref().is_none_or(|s| s.key != k || s.set != set) {
        old = state.take();
        let mut sync = false;
        if let Some(s) = old.as_mut() {
            if s.key[0] == h {
                s.speed(h, 1.);
                sync = s.remaining > 0.;
            }
        }
        *state = Some(Charge {
            key: k,
            set,
            sync_pending: sync,
            ..Default::default()
        });
    }
    (state.as_mut().unwrap(), old)
}
fn factor(w: u8) -> u32 {
    match w {
        6 => 2,
        10 | 11 | 17 => 4,
        0 | 2 | 12 => 15,
        _ => 10,
    }
}
fn weapon(h: Hunter<'_>) -> u8 {
    match EquipmentManager::current().and_then(|m| m.weapons().equipped()) {
        Some(EquippedWeapon::Custom(id)) if id.get() == 17 => 17,
        _ => h.equipped_weapon().unwrap_or(255),
    }
}
unsafe extern "C" fn instantiate(_: EquipmentTarget, _: *const ParamView) -> InstanceHandle {
    1
}
unsafe extern "C" fn strike(_: InstanceHandle, raw: *mut TraitCritContext) {
    let Some(c) = (unsafe { raw.as_ref() }) else {
        return;
    };
    let h = c.player;
    if c.hit_data == 0
        || c.monster == 0
        || c.part_data == 0
        || !local(h)
        || get::<u16>(c.hit_data + 80) == 0
    {
        return;
    }
    let set = Set::read(h);
    if set.mode == Mode::Off || set.leader != c.target.sub_kind as u32 {
        return;
    }
    let bits = get::<u32>(c.hit_data + 72);
    if bits & (THUNDER | DRAGON) == 0 {
        return;
    }
    let Some(actor) = (unsafe { Hunter::from_raw(h) }) else {
        return;
    };
    let hz = zone(c.monster, c.part_data);
    let w = weapon(actor);
    let mut value = 0;
    let mut shell_weight = 0;
    for (idx, bit, id) in [(0, THUNDER, 3), (1, DRAGON, 4)] {
        if bits & bit == 0 || hz[idx] == 0 || !set.accepts(id) {
            continue;
        }
        let stat = panel(h, id);
        // Bowguns have no elemental panel. Use the elemental component of the shell.
        let amount = if stat == 0 {
            let shell = u32::from(get::<u16>(c.hit_data + 80));
            shell_weight += shell * hz[idx];
            shell
        } else {
            stat
        };
        value += amount;
    }
    if value == 0 {
        return;
    }
    let tag = (
        c.monster,
        c.hit_data,
        get(c.hit_data + 52),
        get(c.hit_data + 146),
    );
    let (old, ready, bonus) = STATE.with(|state| {
        let (s, old) = charge(state, h, set);
        if s.last == Some(tag) {
            return (old, false, 0);
        }
        s.last = Some(tag);
        s.panel = value;
        let old_units = s.units;
        // One gauge point is 200 units; integer accumulation retains small bowgun hits.
        s.units =
            (old_units + value * factor(w) * if set.mode == Mode::Twin { 1 } else { 2 }).min(20000);
        // A bowgun's element is part of the projectile, not the equipment stat.
        // Keep fractional damage across hits; never alter the shared ammo data.
        if s.remaining > 0. && shell_weight > 0 {
            s.shell_remainder += shell_weight * (set.element() as u32 - 100);
        }
        let extra = s.shell_remainder / 10000;
        s.shell_remainder %= 10000;
        (old, old_units / set.cost() != s.units / set.cost(), extra)
    });
    drop(old);
    if bonus > 0 {
        if let Some(scene) = unsafe { HurtScene::from_raw(h) } {
            if let Some(m) = scene
                .monsters()
                .find(|m| m.character().actor_address() == c.monster)
            {
                m.queue_part_damage(get(c.part_data + 8), bonus as u16);
            }
        }
    }
    if ready {
        let mut pos = actor.character().position();
        pos[1] += 95.;
        let yaw = actor.target_yaw();
        if set.mode != Mode::Red {
            fx(14, pos, yaw);
        }
        if set.mode != Mode::Blue {
            fx(15, pos, yaw);
        }
    }
}
unsafe extern "C" fn stats(_: InstanceHandle, raw: *mut TraitStatsContext) {
    let Some(c) = (unsafe { raw.as_mut() }) else {
        return;
    };
    let Some(a) = (unsafe { Hunter::local() }) else {
        return;
    };
    let h = a.actor_address();
    if c.equip_calc == 0 || get::<u32>(h + 5060) + 4 != c.equip_calc {
        return;
    }
    let set = Set::read(h);
    if set.mode == Mode::Off || c.target.sub_kind as u32 != set.leader {
        return;
    }
    if !STATE.with(|st| {
        st.as_ref()
            .is_some_and(|s| s.set == set && s.key == key(h) && s.remaining > 0.)
    }) {
        return;
    }
    let scale = |x: i16, k: i32| ((i32::from(x) * k + 50) / 100) as i16;
    if set.mode == Mode::Red || set.mode == Mode::Twin {
        c.attack = scale(
            c.attack,
            if set.four || set.mode == Mode::Twin {
                105
            } else {
                102
            },
        )
    }
    if set.accepts(attr(h, 17)) {
        c.element_1 = scale(c.element_1, set.element())
    }
    if set.accepts(attr(h, 18)) {
        c.element_2 = scale(c.element_2, set.element())
    }
}
impl Charge {
    fn speed(&mut self, h: u32, mul: f32) {
        let now = get::<f32>(h + 5296);
        let base = match self.rate.take() {
            Some((before, after)) if now == after => before,
            _ => now,
        };
        if base > 0. && base.is_finite() {
            let rate = base * mul;
            if rate != now {
                unsafe { action::set_motion_rate(h, rate) }
            }
            if mul != 1. {
                self.rate = Some((base, rate))
            }
        }
    }
    fn fire(&mut self, a: Hunter<'_>) {
        let set = self.set;
        let h = a.actor_address();
        if self.units < set.cost() {
            return;
        }
        let value = match set.mode {
            Mode::Blue => panel(h, 3),
            Mode::Red => panel(h, 4),
            _ => panel(h, 3) + panel(h, 4),
        };
        let power = if value > 0 { value } else { self.panel };
        let mut fixed = 0;
        if set.mode == Mode::Twin {
            let mut odds = if self.remaining > 0. { 40 } else { 20 };
            for (id, extra) in [
                (140, 30),
                (141, 20),
                (142, 10),
                (143, -5),
                (144, -10),
                (145, -15),
            ] {
                if unsafe { a.has_skill(id) } {
                    odds += extra;
                    break;
                }
            }
            let seed = self.last.map_or(0, |x| x.3 as u32);
            self.roll = (self.roll ^ seed)
                .wrapping_mul(1664525)
                .wrapping_add(1013904223);
            fixed = if ((self.roll >> 8) % 100) as i32 >= odds {
                1000
            } else if unsafe { a.has_skill(150) } {
                1400
            } else {
                1250
            };
        }
        self.units -= set.cost();
        self.remaining = if set.four || set.mode == Mode::Twin {
            2400.
        } else {
            1800.
        };
        self.sync_pending = true;
        let yaw = a.target_yaw();
        let mut pos = a.character().position();
        pos[1] += 95.;
        let orb = |k| OwnedEffect::emit_from(&FX, k, Anchor::World(pos, yaw));
        let red = set.mode == Mode::Red;
        fx(if red { 22 } else { 19 }, pos, yaw);
        if set.mode == Mode::Twin {
            fx(22, pos, yaw)
        }
        self.bolts.push(Bolt {
            pos,
            yaw,
            area: a.area(),
            left: 48.,
            set,
            panel: power,
            fixed,
            orb: orb(if red { 42 } else { 41 }),
            second: if set.mode == Mode::Twin {
                orb(42)
            } else {
                OwnedEffect::default()
            },
        });
    }
}
impl Bolt {
    fn advance(&mut self, scene: &HurtScene<'_>, dt: f32) -> bool {
        if self.area != scene.area() || self.left <= 0. {
            return false;
        }
        let (sn, cs) = Angle::from_units(self.yaw).sin_cos();
        let step = 80. * dt.min(self.left);
        let next = [
            self.pos[0] + sn * step,
            self.pos[1],
            self.pos[2] + cs * step,
        ];
        let wall = scene.terrain(self.pos, next);
        let stop = wall.unwrap_or(next);
        let target = scene.sweep(self.pos, stop, if self.fixed > 0 { 105. } else { 56. });
        self.left -= dt;
        if let Some(t) = target {
            if let Some(m) = scene.find_spawn(t.spawn()) {
                let actor = m.character().actor_address();
                let rows: unsafe extern "C" fn(u32) -> u32 =
                    unsafe { core::mem::transmute(forge::mem::text_addr() + 0x710b0) };
                let table = unsafe { rows(actor) };
                if table != 0 {
                    let row = table + 44 * u32::from(t.contact().row);
                    let part = get::<u8>(row + 8);
                    let [blue, red] = zone(actor, row);
                    let k = if self.set.four { 25 } else { 15 };
                    let weight = match self.set.mode {
                        Mode::Blue => k * blue,
                        Mode::Red => k * red,
                        Mode::Twin => 10 * (blue + red),
                        _ => 0,
                    };
                    let damage = self.fixed + self.panel * weight / 100;
                    if part < 8 && damage > 0 {
                        let _ = m.queue_part_hit(part, damage.min(32767) as u16);
                    }
                }
            }
        } else if wall.is_none() && self.left > 0. {
            self.pos = next;
            self.orb.move_to(next, self.yaw);
            self.second.move_to(next, self.yaw);
            return true;
        }
        let impact = target.and_then(|t| scene.position(&t)).unwrap_or(stop);
        if self.set.mode != Mode::Red {
            fx(13, impact, self.yaw)
        }
        if self.set.mode != Mode::Blue {
            fx(16, impact, self.yaw)
        }
        false
    }
}
impl Charge {
    fn clear_auras(&mut self) {
        for a in &mut self.ready_fx {
            a.clear();
        }
        for a in &mut self.buff_fx {
            a.clear();
        }
    }
    fn update_auras(&mut self, a: Hunter<'_>, dt: f32) {
        let area = a.area();
        if self.aura_area != area {
            self.clear_auras();
            self.aura_area = area;
        }
        let base = a.character().position();
        let yaw = a.target_yaw();
        let chest = [base[0], base[1] + 95., base[2]];
        if self.units >= self.set.cost() {
            let (sn, cs) = Angle::from_units(yaw).sin_cos();
            let twin = self.set.mode == Mode::Twin;
            let scale = if twin { 0.30 } else { 0.32 };
            let side = if twin { 34. } else { 28. };
            if self.set.mode != Mode::Red {
                let sign = if twin { -1. } else { 1. };
                let orb_pos = [
                    base[0] - sn * 38. + cs * side * sign,
                    base[1] + 135.,
                    base[2] - cs * 38. - sn * side * sign,
                ];
                self.ready_fx[0].maintain(41, u32::MAX, scale, BLUE_REFRESH, orb_pos, yaw, dt);
            } else {
                self.ready_fx[0].clear();
            }
            if self.set.mode != Mode::Blue {
                let orb_pos = [
                    base[0] - sn * 38. + cs * side,
                    base[1] + 135.,
                    base[2] - cs * 38. - sn * side,
                ];
                self.ready_fx[1].maintain(42, u32::MAX, scale, RED_REFRESH, orb_pos, yaw, dt);
            } else {
                self.ready_fx[1].clear();
            }
        } else {
            self.ready_fx[0].clear();
            self.ready_fx[1].clear();
        }
        if self.remaining > 0. {
            if self.set.mode != Mode::Red {
                self.buff_fx[0].maintain(41, BLUE_SPARK_MASK, 0.75, BLUE_REFRESH, chest, yaw, dt);
            } else {
                self.buff_fx[0].clear();
            }
            if self.set.mode != Mode::Blue {
                self.buff_fx[1].maintain(42, RED_SPARK_MASK, 0.85, RED_REFRESH, chest, yaw, dt);
            } else {
                self.buff_fx[1].clear();
            }
        } else {
            self.buff_fx[0].clear();
            self.buff_fx[1].clear();
        }
    }
}
pub fn clear() {
    drop(STATE.with(Option::take));
}
pub fn update(a: Hunter<'_>) {
    let h = a.actor_address();
    let set = Set::read(h);
    if set.mode == Mode::Off || !unsafe { a.is_alive() } {
        if let Some(mut s) = STATE.with(Option::take) {
            if s.key[0] == h {
                s.speed(h, 1.);
            }
        }
        return;
    }
    let Some(scene) = (unsafe { HurtScene::from_raw(h) }) else {
        return;
    };
    let dt = scene.frames().clamp(0., 3.);
    if dt <= 0. {
        return;
    }
    let mut s = STATE.with(Option::take);
    let (x, old) = charge(&mut s, h, set);
    drop(old);
    if x.sync_pending {
        x.sync_pending = false;
        sync_stats(h);
    }
    let active = x.remaining > 0.;
    x.remaining = (x.remaining - dt).max(0.);
    if x.remaining == 0. && active {
        x.shell_remainder = 0;
        x.sync_pending = true;
    }
    let chord = get::<u32>(h + 5116) & CHORD == CHORD;
    if chord && !x.down && get::<u32>(h + 5068) & 1 != 0 {
        x.fire(a)
    }
    x.down = chord;
    x.speed(h, if x.remaining > 0. { set.speed() } else { 1. });
    x.update_auras(a, dt);
    x.bolts.retain_mut(|b| b.advance(&scene, dt));
    STATE.with(|st| *st = s)
}
static SET: TraitTemplate = {
    let mut t = TraitTemplate::new(c"em149:charge", &[], instantiate);
    t.on_crit_roll = Some(strike);
    t.on_stats = Some(stats);
    t
};
const HAIR_VIS_UPDATE: u32 = 0x28715c;

#[inline]
unsafe fn apply_em149_hair_hide(actor: u32) {
    if actor == 0
        || (get::<u8>(actor + 5068) & 8) != 0
        || (get::<u32>(actor + 0x2464) & 16) != 0
    {
        return;
    }
    let helm = get::<u32>(actor + 9108);
    let hair = get::<u32>(actor + 9112);
    if helm == 0 || hair == 0 || get::<u32>(helm + 0xf0) == 0 {
        return;
    }
    let model = get::<u32>(helm + 0x1380);
    if !(60030..=60037).contains(&model) {
        return;
    }
    let flags = hair + 272;
    unsafe { (flags as *mut u32).write_unaligned(get::<u32>(flags) & !0xffff) };
}

#[forge::hook(offset = 0x28715c)]
unsafe extern "C" fn hair_visibility(actor: u32) {
    unsafe { original!(actor) };
    unsafe { apply_em149_hair_hide(actor) };
}

unsafe extern "C" fn helmet(_: InstanceHandle, raw: *const PartUpdateContext) {
    let Some(c) = (unsafe { raw.as_ref() }) else {
        return;
    };
    if c.actor == 0 || c.part == 0 || c.target.sub_kind != 0 || get::<u32>(c.actor + 9108) != c.part
    {
        return;
    }
    unsafe { apply_em149_hair_hide(c.actor) };
}
static HELM: EffectTemplate = {
    let mut t = EffectTemplate::new(c"em149:helm", &[], instantiate);
    t.on_part_update = Some(helmet);
    t
};
pub fn install() {
    let base = forge::mem::text_addr();
    let vis = (base + HAIR_VIS_UPDATE) as *const u32;
    let vis_ok = unsafe {
        let w0 = vis.read();
        let w1 = vis.add(1).read();
        (w0 == 0xe92d41f0 && w1 == 0xe3a01004) || w0 == 0xe51ff004
    };
    if vis_ok {
        forge::install_hook!(base, hair_visibility);
    } else {
        forge::log::prelude::error!("em149 unsupported hair visibility function");
    }
    let addr = (base + LOOKUP) as *const u32;
    unsafe {
        if addr.read() == 0xe2432001 && addr.add(1).read() == 0xe3520017 {
            forge::sys::hook::forge_hook_create(
                addr as *const c_void,
                resolve as *const c_void,
                core::ptr::null_mut(),
            );
        } else {
            forge::log::prelude::error!("em149 unsupported armor level lookup");
        }
    }
    let Some(mgr) = EquipmentManager::current() else {
        forge::log::prelude::error!("em149 missing equipment manager");
        return;
    };
    if mgr.traits().register_template(&SET).is_err() {
        forge::log::prelude::error!("em149 missing trait service");
    }
    if mgr.effects().register_template(&HELM).is_err() {
        forge::log::prelude::error!("em149 missing helm service");
    }
}
