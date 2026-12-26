//! Owner-side EMC combat tactics for Arbiter Estrellian (em113_02).
//!
//! Integrates Arbiter's Energy Pool (`0..=100%`) and live Arbiter Butterfly (`em113_03`, max 5) count:
//! - Physical attacks (`131,132,133,134,135,136,137,138,139,144,149,151,152,153,154`) cost 0% energy
//!   and siphon Hunter Art gauges (+5%/+10%/+15%) when they connect.
//! - Dragon attacks require and spend energy:
//!   - `155` TripleShoot (三连星弹射击): 15%
//!   - `156` Blow (龙属性吐息): 30%
//!   - `157` ExplodeFull (灭星大爆炸): 50%
//! - Butterfly commands require and spend 15% energy:
//!   - `142` AwakenReplenish (觉醒能量补蝶): 15% (when alive < 5)
//!   - `141` ButterflyStrike (群蝶锁定齐射): 15% (when alive >= 3)
//!   - `158` ButterflyStrikePoint (群蝶定点轰炸): 15% (when alive >= 3)
//! - Movement / Reposition (0% cost):
//!   - `159` BackWalk, `148` SideHop / JumpTurn, `145` CircleAround, `143` Approach, `147` IdlePause, `150` ThreatRoar.

use crate::arbiter_gauge::move_energy;

#[allow(dead_code)]
pub const MAX_ARBITER_FLIES: usize = 5;

// Scene frames, independent of animation speed. A payoff can only be
// followed by its recovery. Control reactions cancel pending continuations.
#[derive(Default)]
pub struct ExFlow {
    pub deliveries: u8,
    pub empowered: bool,
    pub hunt_cd: f32,
    pub volley_cd: f32,
    pub cross_cd: f32,
    pub terminal: bool,
    pub pair_ready: bool,
    pub blocked: bool,
    pub chain: u8,
    pub timer: f32,
}
impl ExFlow {
    pub fn advance(&mut self, dt: f32, hp: u32, max: u32) {
        for cd in [&mut self.hunt_cd, &mut self.volley_cd, &mut self.cross_cd] {
            *cd = (*cd - dt).max(0.);
        }
        self.terminal |= max > 0 && hp > 0 && hp as u64 * 100 <= max as u64 * 35;
    }
    pub fn interrupt(&mut self) {
        self.chain = 0;
        self.timer = 0.;
        self.empowered = false;
    }
    pub fn delivered(&mut self) {
        self.deliveries = (self.deliveries + 1).min(2);
    }
    pub fn arm(&mut self, slot: u8) {
        self.empowered = slot == 155 && self.deliveries >= 2 && self.volley_cd <= 0.;
        if self.empowered {
            self.deliveries = 0;
            self.volley_cd = 1200.;
        }
    }
    pub fn followup(
        &mut self,
        last: u8,
        angry: bool,
        alive: usize,
        tail: bool,
        angle: u16,
        d: f32,
        roll: u32,
    ) -> Option<u8> {
        let chain = core::mem::take(&mut self.chain);
        if matches!(chain, 164 | 165) {
            return Some(chain);
        }
        if chain == 163 {
            if !angry || alive < 3 {
                return None;
            }
            self.chain = 165;
            if tail && angle >= 23300 && (510.0..=1050.).contains(&d) {
                return Some(153);
            }
            if angle <= 8500 && d <= 2600. {
                return Some(154);
            }
            self.chain = 0;
            return Some(165);
        }
        if !angry || self.blocked {
            return None;
        }
        if last == 155 && self.hunt_cd <= 0. && roll < 60 && (d <= 520. || (angle <= 8500 && d <= 2600.)) {
            self.hunt_cd = 480.;
            self.chain = 164;
            return Some(if d <= 520. {
                152
            } else if d <= 1050. {
                151
            } else {
                154
            });
        }
        if self.terminal
            && self.pair_ready
            && self.cross_cd <= 0.
            && alive >= 3
            && (200.0..=2000.).contains(&d)
        {
            self.chain = 163;
            self.cross_cd = 1080.;
            return Some(163);
        }
        None
    }
}
pub struct ArbiterTactics {
    pub ex: ExFlow,
    last: u8,
    previous: u8,
    combo_attacks: u8,
    sidehop_limit: u8,
    sidehop_count: u8,
    recovery: u8,
    dragon_cd: u8,
    explode_cd: u8,
    nova_guard: f32,
    fly_cmd_cd: u8,
    seed: u32,
}

impl Default for ArbiterTactics {
    fn default() -> Self {
        Self {
            ex: ExFlow::default(),
            last: 0,
            previous: 0,
            combo_attacks: 0,
            sidehop_limit: 4,
            sidehop_count: 0,
            recovery: 0,
            dragon_cd: 0,
            explode_cd: 2,
            nova_guard: 0.,
            fly_cmd_cd: 1,
            seed: 0xA2B1_7E02,
        }
    }
}

fn is_attack_slot(slot: u8) -> bool {
    matches!(
        slot,
        131..=139 | 141 | 142 | 144 | 149 | 151..=158
    )
}

impl ArbiterTactics {
    pub fn interrupt_ex(&mut self) {
        self.ex.interrupt();
        if self.last == 155 {
            self.last = 0;
        }
    }
    fn next_rand(&mut self, salt: u32) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(1664525)
            .wrapping_add(1013904223)
            .wrapping_add(salt);
        self.seed
    }

    fn roll_sidehop_limit(&mut self, ex_angry: bool) -> u8 {
        if ex_angry {
            4 + ((self.next_rand(0x7F4A) >> 12) % 3) as u8 // EX Enraged: 4..=6 continuous attacks
        } else {
            3 + ((self.next_rand(0x7F4A) >> 12) % 3) as u8 // Standard: 3..=5
        }
    }

    pub fn guard_nova(&mut self, ex: bool) {
        self.nova_guard = if ex { 3600. } else { 2400. };
    }
    pub fn advance_rage(&mut self, frames: f32) {
        self.nova_guard = (self.nova_guard - frames).max(0.);
    }

    // Spare flock bits 17..24 and 25..31. Round up so ownership transfer
    // cannot bypass the nova gate. A half-health refresh only changes rage.
    pub fn rage_clocks(&self, left: f32) -> u32 {
        let ticks = |frames: f32, step: f32| {
            let n = (frames / step) as u32;
            n + u32::from(frames > n as f32 * step)
        };
        (ticks(self.nova_guard, 15.).min(240) << 17) | (ticks(left, 45.).min(120) << 25)
    }

    pub fn receive_clocks(&mut self, word: u32) -> f32 {
        self.nova_guard = ((word >> 17) & 255).min(240) as f32 * 15.;
        (word >> 25).min(120) as f32 * 45.
    }

    pub fn after_morph(&mut self, ex_mode: bool) {
        self.guard_nova(ex_mode);
        self.recovery = 0;
        self.combo_attacks = 0;
        self.dragon_cd = 0;
        self.sidehop_limit = self.roll_sidehop_limit(ex_mode);
    }

    pub fn wants_turn(&self, bearing: i16, distance: f32, tail: bool) -> bool {
        let angle = bearing.unsigned_abs();
        // A ranged opener still needs the hunter in the forward sector.
        if distance > 800.0 && angle > 8000 {
            return !(tail && distance <= 1050. && angle >= 23300);
        }
        // Only trigger a dedicated turn clip for genuinely large angles (smaller angles steer smoothly in windup!)
        if angle < 11500 {
            return false;
        }
        if angle > 21500 {
            return !tail || self.last == 133 || distance < 240.0;
        }
        self.last == if bearing > 0 { 131 } else { 132 }
    }

    pub fn choose(
        &mut self,
        angry: bool,
        energy: f32,
        bearing: i16,
        distance: f32,
        tail: bool,
        alive_flies: usize,
        ex_mode: bool,
    ) -> u8 {
        let angle = bearing.unsigned_abs();
        let claw = if bearing > 0 { 131 } else { 132 };
        let fling = if bearing > 0 { 134 } else { 135 };
        let r = self.next_rand(distance.to_bits() ^ (bearing as u32) ^ (energy as u32));
        let ex_angry = ex_mode && angry;

        // Don't stack a new attack over armed ground markers.
        if ex_mode && self.ex.blocked {
            self.ex.chain = 0;
            return self.commit(164, angry, true);
        }
        if ex_mode
            && let Some(slot) = self.ex.followup(
                self.last,
                angry,
                alive_flies,
                tail,
                angle,
                distance,
                (r >> 8) % 100,
            )
        {
            return self.commit(slot, angry, true);
        }
        // TL04 is behind the body at impact. Never queue a rear strike
        // just because the last action was a drift or a dash.
        let rear = angle >= 23300;
        let tail_line = tail && rear && (510.0..=1050.0).contains(&distance);
        let forward = angle <= 8500;
        // Full energy still goes through the same random roll after protection.
        let nova_ready = angry
            && (!ex_mode || !self.ex.blocked)
            && self.nova_guard <= 0.
            && self.explode_cd == 0
            && self.last != 157
            && distance < 1050.;
        // 1. After 3 side-hops/jump-turns -> ThreatRoar (150)
        if self.sidehop_count >= 3 && distance <= 800. {
            return self.commit(150, angry, ex_mode);
        }

        // EX #4 Instant Follow-up Chains (ONLY active in G4 EX `q10011400`, zero change to G4 Normal!):
        if ex_angry {
            // A) After Rush Drift (137) -> 80% instant Tail Slam (153) or Back Bite (149)
            if self.last == 137 && rear && distance < 1050.0 && ((r >> 8) % 100) < 80 {
                let chain = if tail_line && ((r >> 16) & 1) == 0 {
                    153
                } else {
                    149
                };
                return self.commit(chain, angry, ex_mode);
            }
            // B) After Side Hop (148) -> 70% instant Round Attack (152) or Dragon Breath (156)
            if self.last == 148 && forward && distance < 1150.0 && ((r >> 8) % 100) < 70 {
                let chain =
                    if energy >= 30.0 && self.dragon_cd == 0 && distance > 720.0 && ((r >> 16) % 3) == 0 {
                        156
                    } else {
                        152
                    };
                return self.commit(chain, angry, ex_mode);
            }
            // C) After Butterfly Salvo (141) / Point Bombard (158) -> immediate boss pressure rush!
            if matches!(self.last, 141 | 158) && forward && distance < 1700.0 {
                let chain = if distance > 900.0 {
                    154 // 前跃突进
                } else if distance > 520.0 {
                    151 // 重前冲撕咬
                } else {
                    152 // 灭星大回旋斩
                };
                return self.commit(chain, angry, ex_mode);
            }
        }

        // 2. After Dash (144) -> RushThumpChange (138) or RushDrift (137) (EX Angry: can chain straight into TailSlam/BackBite!)
        if self.last == 144 && distance < 2400.0 {
            let roll = (r >> 8) % 100;
            if rear && distance <= 1050. && roll < if ex_angry { 80 } else { 55 } {
                return self.commit(if tail_line { 153 } else { 149 }, angry, ex_mode);
            }
            if forward && distance > 800. && roll < 75 {
                return self.commit(138, angry, ex_mode);
            }
            if distance < 800. && !rear && roll >= 75 {
                return self.commit(137, angry, ex_mode);
            }
        }

        // 3. Mandatory reposition (SideHop / JumpTurn 148) after combo_attacks reaches limit
        if self.combo_attacks >= self.sidehop_limit && distance <= 800. {
            return self.commit(148, angry, ex_mode);
        }

        // 4. High-energy Dragon Supernova (157: ExplodeFull, costs 50%; Angry/Stage 3 only)
        if nova_ready && energy >= 50. {
            let roll = (r >> 8) % 100;
            if roll < if energy >= 80.0 { 45 } else { 28 } {
                return self.commit(157, angry, ex_mode);
            }
        }

        // 5. Arbiter Butterfly commands (cost 15% energy)
        if self.fly_cmd_cd == 0 && energy >= 15.0 && distance <= 2600. {
            let roll = (r >> 12) % 100;
            if alive_flies < 3 && self.last != 142 && roll < if angry { 38 } else { 30 } {
                return self.commit(142, angry, ex_mode);
            }
            if distance >= 800.
                && forward
                && alive_flies >= 3
                && self.last != 141
                && self.last != 158
                && roll < if angry { 34 } else { 24 }
            {
                return self.commit(
                    if distance < 1200. || (r & 1) == 0 {
                        141
                    } else {
                        158
                    },
                    angry,
                    ex_mode,
                );
            }
        }

        // 6. Weighted combat selection obeying exact energy costs
        let mut options = [0u8; 64];
        let mut n = 0usize;
        let mut add = |slot: u8, weight: usize| {
            let cost = f32::from(move_energy(slot).cost_pct);
            if energy + 1e-3 < cost || weight == 0 {
                return;
            }
            if slot == self.last && slot != 143 {
                return;
            }
            let w = if slot == self.previous { 1 } else { weight };
            let end = (n + w).min(options.len());
            options[n..end].fill(slot);
            n = end;
        };

        // Em013_u02 normal/awaking override the common F3C2 distance checks.
        // Use centimetres. Break out of idle/reposition chains outside melee.
        if distance > 2200. {
            if forward {
                add(144, 9);
                if distance <= 2600. {
                    add(154, 6);
                }
                if angry && self.dragon_cd == 0 {
                    add(155, 4);
                }
            }
            add(143, 5);
        } else if distance > 1200. {
            if forward {
                add(138, 8);
                add(144, 5);
                add(154, 6);
                add(151, 5);
                if self.dragon_cd == 0 {
                    add(155, 5);
                }
            }
            add(143, 2);
        } else if tail_line {
            add(153, 8);
            add(149, 3);
            add(133, 3);
        } else if distance > 800. {
            if forward {
                add(151, 7);
                add(138, 5);
                add(136, 3);
                if self.dragon_cd == 0 {
                    add(156, if angry { 8 } else { 5 });
                    add(155, 3);
                }
            }
            add(143, 2);
        } else if rear {
            if tail {
                add(133, 6);
            }
            add(149, 5);
            add(152, 4);
        } else if distance >= 400. {
            add(152, 6);
            add(fling, 4);
            if forward {
                add(151, 6);
                add(136, 3);
                if angry && distance >= 720. && self.dragon_cd == 0 {
                    add(156, 4);
                }
            }
            if self.recovery >= 5 && !ex_angry {
                add(145, 2);
            }
        } else {
            add(claw, 6);
            add(fling, 3);
            add(152, 6);
            if forward {
                add(139, if angry { 5 } else { 2 });
            }
            if self.recovery >= 5 && !ex_angry {
                add(159, 1);
            }
        }
        let slot = if n == 0 {
            if distance > 800. { 143 } else { 148 }
        } else {
            options[((r >> 8) as usize) % n]
        };
        self.commit(slot, angry, ex_mode)
    }

    fn commit(&mut self, slot: u8, angry: bool, ex_mode: bool) -> u8 {
        if ex_mode {
            self.ex.arm(slot);
        }
        if matches!(slot, 164 | 165) {
            self.combo_attacks = 0;
            self.sidehop_count = 0;
        } else if slot == 148 {
            self.combo_attacks = 0;
            self.sidehop_limit = self.roll_sidehop_limit(ex_mode && angry);
            self.sidehop_count = self.sidehop_count.saturating_add(1);
        } else if slot == 150 {
            self.sidehop_count = 0;
            self.combo_attacks = 0;
        } else if is_attack_slot(slot) {
            self.combo_attacks = self.combo_attacks.saturating_add(1);
        }
        self.previous = self.last;
        self.last = slot;
        self.dragon_cd = if matches!(slot, 155 | 156) {
            if angry { 1 } else { 2 }
        } else {
            self.dragon_cd.saturating_sub(1)
        };
        self.explode_cd = if slot == 157 {
            5
        } else {
            self.explode_cd.saturating_sub(1)
        };
        self.fly_cmd_cd = if matches!(slot, 141 | 142 | 158) {
            if angry { 2 } else { 3 }
        } else {
            self.fly_cmd_cd.saturating_sub(1)
        };
        self.recovery = if matches!(slot, 143 | 147 | 148 | 150 | 159) {
            0
        } else {
            self.recovery.saturating_add(1)
        };
        slot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragon_and_butterfly_moves_respect_energy_costs() {
        let mut t = ArbiterTactics::default();
        // With 0 energy, NO move costing > 0% may ever be selected!
        for i in 0..80 {
            let slot = t.choose(
                true,
                0.0,
                (i * 1337) as i16,
                400.0 + (i % 5) as f32 * 350.0,
                true,
                4,
                false,
            );
            assert_eq!(
                move_energy(slot).cost_pct,
                0,
                "selected costly slot {slot} with 0 energy!"
            );
        }
        // With 100 energy, Dragon attacks & ExplodeFull DO appear
        let mut saw_dragon = false;
        let mut saw_explode = false;
        for i in 0..150 {
            let slot = t.choose(
                true,
                100.0,
                0,
                if i % 2 == 0 { 650.0 } else { 1200.0 },
                true,
                4,
                true,
            );
            if matches!(slot, 155 | 156) {
                saw_dragon = true;
            }
            if slot == 157 {
                saw_explode = true;
            }
        }
        assert!(saw_dragon, "expected Dragon moves at 100 energy");
        assert!(saw_explode, "expected ExplodeFull at 100 energy");
    }
}
