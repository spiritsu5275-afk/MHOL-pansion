// Accepted damage counts even during control or a flinch. Stage changes and
// the ordinary stagger reset must not reset a one-time part break.
#[derive(Default)]
struct PartBreaks {
    totals: [i32; 8],
    pending: u8,
    tail_cracked: bool,
    seen: u8,
}

// GU award indices 1..4 are unrelated to BDD part numbers.
// (zone, reward index, base damage, joint)
const BREAKS: [(u8, u8, i32, i16); 4] = [
    (0, 1, 1040, 45),
    (2, 2, 1280, 15),
    (3, 3, 880, 18),
    (4, 4, 880, 30),
];

impl PartBreaks {
    fn damage(&mut self, part: u8, amount: i32) {
        if amount <= 0 {
            return;
        }
        let Some(total) = self.totals.get_mut(part as usize) else {
            return;
        };
        let prev = *total;
        *total = prev.saturating_add(amount);
        for (zone, id, limit, _) in BREAKS {
            if part == zone && prev < limit && *total >= limit {
                self.pending |= 1 << id;
            }
        }
    }
}

#[inline(never)]
fn update_parts(ctx: &mut MonsterContext<'_>) -> u8 {
    let actor = ctx.actor_address();
    let status = unsafe { *((actor + 5160) as *const u32) };
    if status == 0 {
        return 0;
    }
    let flags = || unsafe { *((status + 0x5cbe) as *const u8) } & 0x1e;
    let pending = with_state(ctx, |s| core::mem::take(&mut s.breaks.pending)).unwrap_or(0);
    // GU 9D458 owns the persistent credit flags (+5CBE), reward dispatch
    // and network event. A3C94 alone only records the visual mask.
    let award: unsafe extern "C" fn(u32, u32, u32) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x9d458) };
    if pending != 0 && ctx.locally_owned() {
        for (_, id, _, _) in BREAKS {
            if pending & !flags() & (1 << id) != 0 {
                unsafe {
                    award(actor, id as u32, 0);
                }
                ctx.mark_broken_parts(1 << (id + 7));
            }
        }
    }
    // Read back GU credit on both sides. A late guest must not re-award loot.
    let broken = flags();
    if broken == 0 {
        return 0;
    }
    let fresh = with_state(ctx, |s| {
        let new = broken & !s.breaks.seen;
        s.breaks.seen |= broken;
        new
    })
    .unwrap_or(0);
    if fresh != 0 && ctx.in_active_area() {
        for (_, id, _, joint) in BREAKS {
            if fresh & (1 << id) == 0 {
                continue;
            }
            emit_fx_joint(ctx, port_u02::FX_BREAK, joint);
            if let Some(p) = ctx.character().joint_position(joint as u16) {
                port_u02::SOUND.play_monster_at(ctx, port_u02::SE_FLINCH, p);
            }
        }
    }
    broken
}

// Leave the structural skin intact. Extinguish the affected OL particle
// sockets across phase changes, including the two separate foreclaws.
fn lit_socket(broken: u8, joint: i16) -> bool {
    let bit = match joint {
        45 | port_u02::JOINT_HORN_L_TIP | port_u02::JOINT_HORN_R_TIP => 1,
        10 | port_u02::JOINT_WING => 2,
        20 => 3,
        32 => 4,
        _ => return true,
    };
    broken & (1 << bit) == 0
}

fn register_break_rewards() {
    use mhgu_sdk::monster::rewards::{self, Entry, Group};
    const fn item(item: u16, chance: u8) -> Entry {
        Entry {
            chance,
            count: 1,
            item,
        }
    }
    static POOLS: [[Entry; 3]; 4] = [
        [item(60119, 65), item(60114, 30), item(60116, 5)],
        [item(60113, 60), item(60115, 35), item(60116, 5)],
        [item(60120, 70), item(60112, 25), item(60116, 5)],
        [item(60120, 70), item(60112, 25), item(60116, 5)],
    ];
    // Avoid VSHLL.i32 #32 in Recomp 0.21.8 by letting the NRO loader
    // relocate immutable groups instead of packing pointers at runtime.
    const fn group(i: usize) -> Group<'static> {
        Group {
            condition: (BREAKS[i].1 + 1) * 10,
            entries: &POOLS[i],
        }
    }
    static GROUPS: [Group<'static>; 4] = [group(0), group(1), group(2), group(3)];
    // MRW1 copies the rows before returning. Both quests are rank 4.
    if rewards::register(port_u02::SPECIES, 4, &GROUPS).is_err() {
        forge::log::prelude::error!("arbiter: part rewards unavailable (MRW1)");
    }
}
