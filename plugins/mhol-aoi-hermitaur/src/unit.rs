//! Release-tracked particle unit ownership for BankSource emissions.
//! Drops cleanly stop every live unit via `particle::stop_unit`, preventing
//! dangling unit handles or leaked particle references across scene transitions.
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
        static OBSERVER_READY: AtomicBool = AtomicBool::new(false);
        if !OBSERVER_READY.load(Ordering::Acquire) {
            if !particle::observe_release(released) {
                return Self(0);
            }
            OBSERVER_READY.store(true, Ordering::Release);
        }
        let mut units = Vec::new();
        unsafe {
            bank.emit_tracked(route, anchor, |unit| units.push(unit));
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

    /// Translate position while keeping any initial `Anchor::ScaledWorld` scale intact.
    pub fn move_pos(&self, position: [f32; 3]) -> bool {
        let Some(slot_u16) = self.0.checked_sub(1) else {
            return false;
        };
        let mut small = [0u32; 16];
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
            unsafe { particle::move_world_unit(unit, position) };
        }
        n > 0
    }
}

impl Drop for OwnedEffect {
    fn drop(&mut self) {
        let id = core::mem::take(&mut self.0);
        if id == 0 {
            return;
        }
        let mut units = Vec::new();
        POOL.with(|pool| pool.drain_slot(id, &mut units));
        for unit in units {
            unsafe { particle::stop_unit(unit) };
        }
    }
}
