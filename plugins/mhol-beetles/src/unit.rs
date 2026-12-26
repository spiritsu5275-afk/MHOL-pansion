use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    particle::{self, Anchor},
    sync::Shared,
};
struct SlotPool {
    slots: Vec<Vec<u32>>,
    free: Vec<u16>,
    by_unit: Vec<(u32, u16)>,
}

impl SlotPool {
    const fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            by_unit: Vec::new(),
        }
    }

    fn insert(&mut self, units: &[u32]) -> u16 {
        if units.is_empty() {
            return 0;
        }
        let slot_idx = if let Some(idx) = self.free.pop() {
            usize::from(idx)
        } else {
            let Ok(idx) = u16::try_from(self.slots.len()) else {
                return 0;
            };
            if idx == u16::MAX {
                return 0;
            }
            self.slots.push(Vec::new());
            usize::from(idx)
        };
        let slot_u16 = slot_idx as u16;
        let slot = &mut self.slots[slot_idx];
        slot.clear();
        slot.extend_from_slice(units);
        for &unit in units {
            match self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
                Ok(idx) => {
                    let prev = self.by_unit[idx].1;
                    if prev != slot_u16 {
                        self.slots[usize::from(prev)].retain(|&u| u != unit);
                    }
                    self.by_unit[idx].1 = slot_u16;
                }
                Err(idx) => self.by_unit.insert(idx, (unit, slot_u16)),
            }
        }
        slot_u16 + 1
    }

    fn remove_unit(&mut self, unit: u32) {
        if let Ok(idx) = self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
            let (_, slot_idx) = self.by_unit.remove(idx);
            let slot = &mut self.slots[usize::from(slot_idx)];
            if let Some(pos) = slot.iter().position(|&u| u == unit) {
                slot.swap_remove(pos);
            }
        }
    }

    fn drain_slot(&mut self, id: u16, out: &mut Vec<u32>) {
        let Some(slot_u16) = id.checked_sub(1) else {
            return;
        };
        let Some(slot) = self.slots.get_mut(usize::from(slot_u16)) else {
            return;
        };
        for &unit in slot.iter() {
            out.push(unit);
            if let Ok(idx) = self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
                self.by_unit.remove(idx);
            }
        }
        slot.clear();
        self.free.push(slot_u16);
    }
}

static POOL: Shared<SlotPool> = Shared::new(SlotPool::new());

extern "C" fn released(unit: u32) {
    POOL.with(|pool| pool.remove_unit(unit));
}

#[derive(Default)]
pub struct OwnedEffect(u16);

impl OwnedEffect {
    #[inline(never)]
    pub fn emit_from(bank: &'static particle::BankSource, route: usize, anchor: Anchor) -> Self {
        Self::emit_masked(bank, route, anchor, u32::MAX)
    }

    pub fn emit_masked(bank: &'static particle::BankSource, route: usize, anchor: Anchor, mask: u32) -> Self {
        static OBSERVER_READY: AtomicBool = AtomicBool::new(false);
        if !OBSERVER_READY.load(Ordering::Acquire) {
            if !particle::observe_release(released) {
                return Self(0);
            }
            OBSERVER_READY.store(true, Ordering::Release);
        }
        let mut units = Vec::new();
        unsafe {
            if mask == u32::MAX {
                bank.emit_tracked(route, anchor, |unit| units.push(unit));
            } else {
                bank.emit_layers(route, anchor, mask, |_, unit| units.push(unit));
            }
        }
        let id = POOL.with(|pool| pool.insert(&units));
        if id == 0 && !units.is_empty() {
            for &unit in &units {
                unsafe { particle::stop_unit(unit) };
            }
            return Self(0);
        }
        Self(id)
    }

    pub fn move_to(&self, position: [f32; 3], heading: u16) -> bool {
        self.pose(position, [0, heading, 0])
    }

    pub fn active(&self) -> bool {
        self.0 != 0 && POOL.with(|pool| !pool.slots[usize::from(self.0 - 1)].is_empty())
    }

    pub fn pose(&self, position: [f32; 3], angles: [u16; 3]) -> bool {
        let Some(slot_u16) = self.0.checked_sub(1) else {
            return false;
        };
        // The hunter's three butterflies move 12 one/two-layer effects per
        // update. Snapshot small handles on the stack, unlock before GU calls.
        let mut small = [0u32; 32];
        let mut large = Vec::new();
        let n = POOL.with(|pool| {
            let Some(slot) = pool.slots.get(usize::from(slot_u16)) else {
                return 0;
            };
            if slot.len() <= small.len() {
                small[..slot.len()].copy_from_slice(slot);
            } else {
                large.extend_from_slice(slot);
            }
            slot.len()
        });
        let units = if n <= small.len() {
            &small[..n]
        } else {
            large.as_slice()
        };
        for &unit in units {
            unsafe { particle::pose_world_unit(unit, position, angles) };
        }
        !units.is_empty()
    }
}

impl Drop for OwnedEffect {
    fn drop(&mut self) {
        if self.0 == 0 {
            return;
        }
        let mut units = Vec::new();
        POOL.with(|pool| pool.drain_slot(self.0, &mut units));
        for unit in units {
            unsafe { particle::stop_unit(unit) };
        }
    }
}
