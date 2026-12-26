// Em013 / Em013_u01: counter is decremented at Decider_Attack, not per clip.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
enum Next {
    #[default]
    Start,
    Confront,
    AfterApproach,
    Disengage,
    General,
    Hop,
    SecondBite,
    Thump,
    Besiege,
    Threat,
}
const CAL_INTERVAL: u8 = 4;
const CAL_COOLDOWN: f32 = 15.0 * 60.0;
pub struct Tactics {
    next: Next,
    fungus: u8,
    assemble: u8,
    seed: u32,
    besiege_cd: f32,
}
impl Default for Tactics {
    fn default() -> Self {
        Self {
            next: Next::Start,
            fungus: 4,
            assemble: 3,
            seed: 0x113046,
            besiege_cd: 0.,
        }
    }
}
impl Tactics {
    pub fn reset(&mut self) {
        self.next = Next::Start;
        self.fungus = 7;
        self.assemble = 3;
    }
    // Measured in simulation frames, independent of action speed. Flinches,
    // phase changes and zone transfers must not clear the cooldown.
    pub fn advance(&mut self, dt: f32) {
        self.besiege_cd = (self.besiege_cd - dt.clamp(0., 3.)).max(0.);
    }
    // Opening and rage roars must also delay the next Doom siege.
    pub fn block_siege(&mut self) {
        self.besiege_cd=CAL_COOLDOWN;
    }
    pub fn launched(&mut self) {
        self.besiege_cd = CAL_COOLDOWN;
        self.assemble = CAL_INTERVAL;
        self.next = Next::Start;
    }
    fn siege(&mut self, cal: bool) -> u8 {
        if cal {
            self.launched();
        }
        141
    }
    pub fn interrupt(&mut self) {
        self.next = Next::Start;
    }
    fn roll(&mut self, n: u32) -> u32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) % n
    }
    fn pick(&mut self, list: &[u8]) -> u8 {
        list[self.roll(list.len() as u32) as usize]
    }
    pub fn wants_turn(&self, stage: u8, bearing: i16, d: f32, tail: bool) -> bool {
        let angle = bearing.unsigned_abs();
        !matches!(self.next, Next::Besiege | Next::Disengage)
            && (angle > 10923
                && (self.next == Next::SecondBite
                    || self.next == Next::Thump
                    || (stage == 1 && self.next == Next::Start)
                    || d > 1650.
                    || (!tail && angle > 24576)))
    }
    // 151/152 use distinct action IDs so guests play the same transformation.
    pub fn choose(
        &mut self,
        stage: u8,
        b: i16,
        d: f32,
        tail: bool,
        alive: usize,
        cal: bool,
        ready: bool,
    ) -> u8 {
        let can_siege = !cal || (ready && self.besiege_cd <= 0.);
        let a = b.unsigned_abs();
        let side = (10923..=24576).contains(&a);
        let back = a > 24576;
        self.seed ^= (b as u32).rotate_left(15) ^ d.to_bits();
        let mut step = core::mem::take(&mut self.next);
        if step == Next::Start {
            if stage == 0 {
                self.fungus = self.fungus.saturating_sub(1);
                if self.fungus == 0 {
                    return 151;
                }
                if alive < 4 {
                    self.next = Next::Confront;
                    return 142;
                }
                step = Next::Confront;
            } else if stage == 1 {
                self.next = if !cal && self.roll(4) == 0 {
                    Next::Threat
                } else {
                    Next::General
                };
                return if d > 1500. {
                    136
                } else if d > 900. {
                    self.pick(&[134, 135])
                } else {
                    self.pick(&[134, 135, 139])
                };
            } else {
                self.assemble = self.assemble.saturating_sub(1);
                if self.assemble == 0 {
                    self.assemble = if cal { CAL_INTERVAL } else { 7 };
                    if can_siege {
                        if d < if cal { 400. } else { 800. } {
                            self.next = Next::Besiege;
                            return 140;
                        }
                        return self.siege(cal);
                    }
                }
                step = Next::General;
            }
        }
        match step {
            Next::Besiege if can_siege => return self.siege(cal),
            Next::Threat => {
                self.next = Next::General;
                return 150;
            }
            Next::Confront | Next::AfterApproach => {
                if d >= 600. {
                    if step == Next::Confront {
                        self.next = Next::AfterApproach;
                    }
                    return if d > 1200. { 144 } else { 143 };
                }
                self.next = Next::Disengage;
                if self.roll(2) == 0 {
                    return if b > 0 { 131 } else { 132 };
                }
                if a <= 8192 {
                    self.next = Next::SecondBite;
                    return 130;
                }
                return if back { 149 } else { self.pick(&[134, 135]) };
            }
            Next::Disengage => {
                return if d < 800. {
                    140
                } else if d > 1450. {
                    144
                } else {
                    if cal { self.pick(&[145, 143]) } else { self.pick(&[145, 150, 143]) }
                };
            }
            Next::SecondBite => return if d < 730. && a <= 10923 { 130 } else { 143 },
            Next::Thump => return if d > 1300. { 144 } else { 138 },
            Next::Hop => {
                return if d > 1200. {
                    144
                } else {
                    self.pick(&[134, 135, 136, 138])
                };
            }
            _ => {}
        }
        if d > 1200. {
            if side {
                self.next = Next::Hop;
                return 148;
            }
            if d > 1900. {
                return 144;
            }
            let slot = self.pick(&[144, 137, 138]);
            if slot == 137 {
                self.next = Next::Thump
            }
            return slot;
        }
        if side && (d > 600. || self.roll(5) == 0) {
            self.next = Next::Hop;
            return 148;
        }
        let slot = if back && d > 600. {
            self.pick(&[134, 140, 133, 149])
        } else if back {
            self.pick(&[134, 135, 149, 133, 140, 131, 132])
        } else if side {
            self.pick(&[if b > 0 { 132 } else { 131 }, 134, 135, 136])
        } else if d > 600. {
            self.pick(&[140, 130, 134, 135, 136])
        } else {
            self.pick(&[130, 134, 135, 131, 132, 136, 145])
        };
        if slot == 130 {
            self.next = Next::SecondBite
        }
        if slot == 133 && !tail { 149 } else { slot }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boss_loops() {
        for cal in [false, true] {
            let mut t = Tactics::default();
            for n in 1..=4 {
                assert_eq!(t.choose(0, 0, 450., true, 4, cal, true) == 151, n == 4);
                while t.next != Next::Start {
                    t.choose(0, 0, 450., true, 4, cal, true);
                }
            }
            for _ in 0..100 {
                assert!(t.choose(1, 0, 1700., true, 4, cal, true) < 151)
            }
            t.reset();
            for n in 1..=24 {
                for _ in 0..150 {
                    t.advance(2.);
                }
                assert_eq!(
                    t.choose(2, 0, 2000., true, 4, cal, true) == 141,
                    n >= 3 && (n - 3) % if cal { 4 } else { 7 } == 0
                );
            }
            t.reset();
            for n in 1..=7 {
                assert_eq!(t.choose(0, 0, 450., true, 4, cal, true) == 151, n == 7);
                while t.next != Next::Start {
                    t.choose(0, 0, 450., true, 4, cal, true);
                }
            }
        }
    }
    #[test]
    fn cooldown_and_eligibility() {
        for dt in [1., 2.] {
            let mut t = Tactics::default();
            for _ in 0..2 {
                assert_eq!(t.choose(2, 0, 2100., true, 4, true, true), 144);
            }
            assert_eq!(t.choose(2, 0, 2100., true, 4, true, true), 141);
            t.interrupt();
            t.reset();
            for _ in 0..((900. / dt) as usize - 1) {
                t.advance(dt);
            }
            t.assemble = 1;
            assert_ne!(t.choose(2, 0, 2100., true, 4, true, true), 141);
            t.advance(dt);
            for _ in 0..3 {
                assert_ne!(t.choose(2, 0, 2100., true, 4, true, true), 141);
            }
            assert_eq!(t.choose(2, 0, 2100., true, 4, true, true), 141);
        }
        let mut t = Tactics::default();
        t.assemble = 1;
        assert_eq!(t.choose(2, 0, 250., true, 4, true, true), 140);
        assert_eq!(t.choose(2, 0, 2100., true, 4, true, false), 144);
        for _ in 0..32 {
            assert_eq!(t.choose(2, 0, 2100., true, 4, true, false), 144);
        }
    }
    #[test]
    fn live_followup() {
        let mut t = Tactics::default();
        assert_eq!(t.choose(1, 0, 1600., true, 4, false, true), 136);
        t.next = Next::SecondBite;
        assert_eq!(t.choose(2, 0, 1800., true, 4, false, true), 143);
        for cal in [false, true] {
            t.assemble = 1;
            assert_eq!(
                t.choose(2, 0, 600., true, 4, cal, true),
                if cal { 141 } else { 140 }
            );
            if !cal {
                assert_eq!(t.choose(2, 0, 900., true, 4, cal, true), 141)
            }
        }
    }
}
