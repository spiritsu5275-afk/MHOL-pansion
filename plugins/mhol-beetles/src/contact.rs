// GU 1.4. Read GU's already expanded shapes only during the collision pass.
// Never attach a proxy monster or consume a hunter's native strike.
use super::*;
use mhgu_sdk::hunter::Hunter;
fn get<T: Copy>(a: u32) -> T {
    unsafe { (a as *const T).read_unaligned() }
}
#[forge::hook(offset = 0x16abac)]
unsafe fn after_expand(manager: u32) -> u32 {
    let result = original!(manager);
    let Some(h) = (unsafe { Hunter::local() }) else {
        gear::clear();
        return result;
    };
    if manager == 0 || !h.is_quest() {
        gear::clear();
        return result;
    }
    gear::update(h);
    if !ACTORS.with(|a| a.iter().flatten().any(|s| s.b.orbs.destructible())) {
        return result;
    }
    let area = h.area();
    let mut next = get::<u32>(manager + 8224);
    let used = get::<u32>(manager + 10288).min(64);
    for _ in 0..256 {
        if next == 0 {
            break;
        }
        let hit = next;
        next = get(hit + 44);
        if get::<u32>(hit + 12) != h.actor_address()
            || get::<u8>(hit + 5) == 0
            || get::<u8>(hit + 7) != area
            || get::<f32>(hit + 92) > 0.
            || get::<f32>(hit + 96) <= 0.
            || get::<u16>(hit + 56) == 0
        {
            continue;
        }
        let first = get::<u32>(hit + 28);
        let resource = get::<u32>(hit + 132);
        if first >= used || resource == 0 {
            continue;
        }
        let vt = get::<u32>(resource);
        if vt == 0 {
            continue;
        }
        let f = get::<u32>(vt + 68);
        if f == 0 {
            continue;
        }
        let lookup: unsafe extern "C" fn(u32, u32) -> u32 = unsafe { core::mem::transmute(f) };
        let group = unsafe { lookup(resource, get(hit + 136)) };
        if group == 0 {
            continue;
        }
        let rows = get::<u32>(group + 8);
        if rows == 0 {
            continue;
        }
        for i in 0..get::<u32>(group + 4).min(used - first) {
            if get::<u32>(rows + i * 4) == 0 {
                continue;
            }
            let shape = manager + 8240 + 32 * (first + i);
            let k = get::<u8>(shape);
            if !(1..=3).contains(&k) {
                continue;
            }
            let r = get::<f32>(shape + 4);
            let a = get::<Point>(shape + 8);
            let b = if k == 1 { a } else { get::<Point>(shape + 20) };
            if !(r > 0. && r < 3000.) {
                continue;
            }
            ACTORS.with(|actors| {
                for entry in actors.iter_mut().flatten() {
                    if entry.b.area == area {
                        entry.b.orbs.strike(a, b, r)
                    }
                }
            });
        }
    }
    result
}
// GU 1.4 submits a contact grade here after the hitzone and sharpness
// calculation, before it chooses the hunter's slow/full stop at 16DB68.
// Only promote a real, non-bouncing melee contact against our own monsters.
// The hit's power, effective ratio, critical roll and stop duration stay native.
#[forge::hook(offset = 0x1720d4)]
unsafe fn weak_contact(
    manager: u32,
    hit: u32,
    target: u32,
    part: u32,
    hunter: u32,
    grade: u32,
) -> u32 {
    let mut response = grade;
    if (2..=3).contains(&grade)
        && hit != 0
        && part != 0
        && target != 0
        && hunter != 0
        && get::<u32>(hit + 112) == hunter
        && get::<u8>(hit + 110) == 0
        && get::<u8>(hit + 48) & 0x29 == 0x28
        && get::<u16>(part + 10) & 0x2000 == 0
        && ACTORS.with(|a| a.iter().flatten().any(|e| e.actor == target))
        && let Some(ctx) = (unsafe { MonsterContext::from_raw(target) })
        && port::boss(ctx.kind())
        && get::<u8>(part + 6) < 8
    {
        let zone =
            get::<u32>(get::<u32>(target + 5160) + 0x418 + 4 * u32::from(get::<u8>(part + 6)));
        if zone != 0 {
            let cut = u32::from(get::<u8>(zone));
            let blunt = u32::from(get::<u8>(zone + 1));
            let w = u32::from(get::<u8>(hunter + 11120));
            let b = u32::from(get::<u8>(hunter + 11121));
            if (w != 0 || b != 0) && (if cut * w > blunt * b { cut } else { blunt }) >= 45 {
                response = 4;
                unsafe {
                    ((hit + 6) as *mut u8).write(4);
                }
            }
        }
    }
    original!(manager, hit, target, part, hunter, response)
}
pub fn install() {
    forge::install_hook!(forge::mem::text_addr(), weak_contact);
    forge::install_hook!(forge::mem::text_addr(), after_expand);
}
