//! Authoritative 6-state stagger, part-break escalation, and CC suppression engine for Estrellian.
//!
//! Part indices (matching BDD/DTT):
//! - 0: Head (头部)       — Small -> Medium -> Large -> Large... ; mults: 1.0 -> 1.15 -> 1.40 -> 1.60 -> 1.50
//! - 1: Neck (脖子)       — Small <-> Medium cycle               ; mults: 1.0 -> 1.10 -> 1.35 -> 1.50
//! - 2: Body (身子)       — Small <-> Medium cycle               ; mults: 1.0 -> 1.10 -> 1.35 -> 1.50
//! - 3: LeftHand (前腿L)  — Small <-> Medium cycle               ; mults: 1.0 -> 1.10 -> 1.35 -> 1.50
//! - 4: RightHand (前腿R) — Small <-> Medium cycle               ; mults: 1.0 -> 1.10 -> 1.35 -> 1.50
//! - 5: LeftFoot (后腿L)  — Medium always                        ; mults: 1.0 -> 1.10 -> 1.35 -> 1.50
//! - 6: RightFoot (后腿R) — Medium always                        ; mults: 1.0 -> 1.10 -> 1.35 -> 1.50
//! - 7: Tail (尾部)       — Small <-> Medium cycle               ; mults: 1.0 -> 1.30 -> 1.50
//!                          + Break Stage 1 -> TailBreak1 (resets all parts, keeps tail cycle/count)
//!                          + Break Stage 2 -> TailSever  (resets all parts, keeps tail cycle/count)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaggerKind {
    Small,      // 小硬直：缩起头和身体 (em013_61)
    Medium,     // 中硬直：后仰且撑地 (em013_73[0..52] -> e031_62)
    Large,      // 大硬直：后仰并倒地 -> 倒地循环 -> 起身 (em013_73 -> e031_66 x3 -> em013_67)
    TailBreak1, // 尾部小硬直：尾部一阶段破坏，向前摔倒 -> 起身 (em013_74 -> em013_67)
    TailSever,  // 断尾硬直：尾部二阶段破坏，向前摔倒并回正 (em013_74 -> em013_75)
    AirDunk,    // 空中击坠：正后翻下落至坠地 -> 衔接大硬直倒地循环 -> 起身
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveStagger {
    pub kind: StaggerKind,
    pub part: u8,
    pub counts_toward_escalation: bool,
    pub resets_all_parts: bool,
}

#[derive(Clone, Debug)]
pub struct StaggerTracker {
    pub base_thresholds: [i32; 8],
    pub buildup: [i32; 8],
    pub completions: [u8; 8],
    pub tail_stage_seen: u8,
    pub active: Option<ActiveStagger>,
    pub pending_trigger: Option<ActiveStagger>,
}

impl Default for StaggerTracker {
    fn default() -> Self {
        Self::new([320, 280, 420, 280, 280, 260, 260, 350])
    }
}

impl StaggerTracker {
    pub const fn new(base_thresholds: [i32; 8]) -> Self {
        Self {
            base_thresholds,
            buildup: [0; 8],
            completions: [0; 8],
            tail_stage_seen: 0,
            active: None,
            pending_trigger: None,
        }
    }

    /// Exact escalation multiplier per part after `completions[part]` completed staggers.
    pub fn threshold_multiplier(&self, part: u8) -> f32 {
        let c = self.completions.get(usize::from(part)).copied().unwrap_or(0);
        match part {
            // Head: 1.0 -> 1.15 -> 1.40 -> 1.60 -> 1.50 thereafter
            0 => match c {
                0 => 1.0,
                1 => 1.15,
                2 => 1.40,
                3 => 1.60,
                _ => 1.50,
            },
            // Tail: 1.0 -> 1.30 -> 1.50 thereafter
            7 => match c {
                0 => 1.0,
                1 => 1.30,
                _ => 1.50,
            },
            // Neck(1), Body(2), Forelegs(3,4), Hindlegs(5,6): 1.0 -> 1.10 -> 1.35 -> 1.50
            _ => match c {
                0 => 1.0,
                1 => 1.10,
                2 => 1.35,
                _ => 1.50,
            },
        }
    }

    pub fn effective_threshold(&self, part: u8) -> i32 {
        let base = self.base_thresholds.get(usize::from(part)).copied().unwrap_or(320);
        ((base as f32) * self.threshold_multiplier(part) + 0.5) as i32
    }

    fn normal_kind_for(&self, part: u8) -> StaggerKind {
        let c = self.completions.get(usize::from(part)).copied().unwrap_or(0);
        match part {
            // Head: Small -> Medium -> Large once, then Large forever
            0 => match c {
                0 => StaggerKind::Small,
                1 => StaggerKind::Medium,
                _ => StaggerKind::Large,
            },
            // Hind legs: always Medium
            5 | 6 => StaggerKind::Medium,
            // Neck, Body, Forelegs, Tail: Small <-> Medium cycle
            _ => {
                if c % 2 == 0 {
                    StaggerKind::Small
                } else {
                    StaggerKind::Medium
                }
            }
        }
    }

    /// Record incoming damage to `part`.
    /// - `in_high_cc`: true if monster is in paralysis, stun, sleep, trap, mount, or downed/staggering.
    /// - `is_airborne`: true if monster is currently mid-air (e.g. JumpPressure / JumpBack / SideHop).
    /// Returns `Some(ActiveStagger)` when a new stagger action should be triggered immediately.
    pub fn on_damage(
        &mut self,
        part: u8,
        amount: i32,
        in_high_cc: bool,
        is_airborne: bool,
    ) -> Option<ActiveStagger> {
        if part >= 8 || amount <= 0 {
            return None;
        }
        let idx = usize::from(part);
        // Do not accumulate into the triggering part while its own stagger hasn't finished yet.
        if self.active.is_some_and(|a| a.part == part) {
            return None;
        }
        self.buildup[idx] = self.buildup[idx].saturating_add(amount);
        let limit = self.effective_threshold(part);
        if self.buildup[idx] < limit {
            return None;
        }

        // Rule 1: During higher-priority CC (para/stun/trap/down/mount/sleep) or an active stagger,
        // filling a part's gauge triggers NO flinch animation, but resets that part's buildup to 0.
        if in_high_cc || self.active.is_some() || self.pending_trigger.is_some() {
            self.buildup[idx] = 0;
            return None;
        }

        // Rule 6: While airborne, any part reaching its stagger threshold triggers AirDunk!
        let stagger = if is_airborne {
            ActiveStagger {
                kind: StaggerKind::AirDunk,
                part,
                counts_toward_escalation: true,
                resets_all_parts: false,
            }
        } else {
            ActiveStagger {
                kind: self.normal_kind_for(part),
                part,
                counts_toward_escalation: true,
                resets_all_parts: false,
            }
        };
        self.buildup[idx] = 0;
        self.pending_trigger = Some(stagger);
        Some(stagger)
    }

    /// Poll GU's `part_break_stage(7)` (`0 -> 1 -> 2`).
    /// - Stage 1 -> `TailBreak1` (尾部小硬直)
    /// - Stage 2 -> `TailSever` (断尾硬直)
    /// Both reset ALL parts' stagger gauges and NEVER interrupt tail's normal escalation/cycle count.
    /// `in_true_cc` MUST ONLY be true for genuine higher-priority CC (para/stun/sleep/trap/mount/down),
    /// NOT for GU's simultaneous native group-10 part-break reaction!
    pub fn on_tail_stage(&mut self, stage: u8, in_true_cc: bool) -> Option<ActiveStagger> {
        if stage <= self.tail_stage_seen {
            return None;
        }
        self.tail_stage_seen = stage;
        let kind = if stage >= 2 {
            StaggerKind::TailSever
        } else {
            StaggerKind::TailBreak1
        };
        // Rule 5: Tail break & sever refresh ALL parts' stagger gauges!
        self.buildup = [0; 8];
        if in_true_cc {
            // Respect Rule 1 during higher CC (tail still detaches externally on stage 2).
            return None;
        }
        let stagger = ActiveStagger {
            kind,
            part: 7,
            counts_toward_escalation: false, // Rule 5: does NOT interrupt tail's escalation count or Small/Med cycle!
            resets_all_parts: true,
        };
        // Preempt any normal stagger queued on the exact same severing/breaking hit!
        self.pending_trigger = Some(stagger);
        Some(stagger)
    }

    /// Called when GU actually enters group-10 stagger action (`10:7` or `10:114..=117`).
    pub fn begin_reaction(&mut self, fallback_part: u8, is_airborne: bool) -> ActiveStagger {
        let chosen = self.pending_trigger.take().unwrap_or_else(|| {
            let p = fallback_part.min(7);
            let kind = if is_airborne {
                StaggerKind::AirDunk
            } else {
                self.normal_kind_for(p)
            };
            ActiveStagger {
                kind,
                part: p,
                counts_toward_escalation: true,
                resets_all_parts: false,
            }
        });
        self.active = Some(chosen);
        chosen
    }

    /// Called once the stagger animation finishes and Estrellian has recovered / stood back up.
    /// Refreshes buildup to 0 and increments escalation count (if normal stagger).
    pub fn finish_reaction(&mut self) {
        if let Some(done) = self.active.take() {
            if done.resets_all_parts {
                self.buildup = [0; 8];
            } else if done.part < 8 {
                self.buildup[usize::from(done.part)] = 0;
            }
            if done.counts_toward_escalation && done.part < 8 {
                let c = &mut self.completions[usize::from(done.part)];
                *c = c.saturating_add(1);
            }
        }
    }

    /// Abort active stagger cleanly if interrupted by higher-priority CC (trap/para/stun/sleep/death).
    pub fn cancel_active(&mut self) {
        self.finish_reaction();
        self.pending_trigger = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger_and_complete(st: &mut StaggerTracker, part: u8, air: bool) -> StaggerKind {
        let thr = st.effective_threshold(part);
        assert!(st.on_damage(part, thr - 1, false, air).is_none());
        let trig = st.on_damage(part, 1, false, air).expect("should trigger");
        let act = st.begin_reaction(part, air);
        assert_eq!(act.kind, trig.kind);
        st.finish_reaction();
        assert_eq!(st.buildup[usize::from(part)], 0);
        act.kind
    }

    #[test]
    fn rule1_higher_cc_suppresses_flinch_and_resets_gauge() {
        let mut st = StaggerTracker::new([100; 8]);
        assert!(st.on_damage(0, 60, true, false).is_none());
        assert_eq!(st.buildup[0], 60);
        // Reaching 100 while paralyzed/stunned/trapped/downed/mounted triggers NO flinch and resets to 0
        assert!(st.on_damage(0, 50, true, false).is_none());
        assert_eq!(st.buildup[0], 0);
        assert_eq!(st.completions[0], 0);
    }

    #[test]
    fn rule2_hind_legs_medium_and_escalation() {
        let mut st = StaggerTracker::new([100; 8]);
        for part in [5u8, 6u8] {
            assert_eq!(st.effective_threshold(part), 100);
            assert_eq!(trigger_and_complete(&mut st, part, false), StaggerKind::Medium);
            assert_eq!(st.effective_threshold(part), 110);
            assert_eq!(trigger_and_complete(&mut st, part, false), StaggerKind::Medium);
            assert_eq!(st.effective_threshold(part), 135);
            assert_eq!(trigger_and_complete(&mut st, part, false), StaggerKind::Medium);
            assert_eq!(st.effective_threshold(part), 150);
            assert_eq!(trigger_and_complete(&mut st, part, false), StaggerKind::Medium);
            assert_eq!(st.effective_threshold(part), 150);
        }
    }

    #[test]
    fn rule3_neck_body_forelegs_small_medium_cycle_and_escalation() {
        let mut st = StaggerTracker::new([100; 8]);
        for part in [1u8, 2, 3, 4] {
            let kinds = [
                trigger_and_complete(&mut st, part, false),
                trigger_and_complete(&mut st, part, false),
                trigger_and_complete(&mut st, part, false),
                trigger_and_complete(&mut st, part, false),
            ];
            assert_eq!(kinds, [StaggerKind::Small, StaggerKind::Medium, StaggerKind::Small, StaggerKind::Medium]);
            assert_eq!(st.effective_threshold(part), 150);
        }
    }

    #[test]
    fn rule4_head_cycle_and_exact_multipliers() {
        let mut st = StaggerTracker::new([100; 8]);
        assert_eq!(st.effective_threshold(0), 100);
        assert_eq!(trigger_and_complete(&mut st, 0, false), StaggerKind::Small);
        assert_eq!(st.effective_threshold(0), 115);
        assert_eq!(trigger_and_complete(&mut st, 0, false), StaggerKind::Medium);
        assert_eq!(st.effective_threshold(0), 140);
        assert_eq!(trigger_and_complete(&mut st, 0, false), StaggerKind::Large);
        assert_eq!(st.effective_threshold(0), 160);
        assert_eq!(trigger_and_complete(&mut st, 0, false), StaggerKind::Large);
        assert_eq!(st.effective_threshold(0), 150);
        assert_eq!(trigger_and_complete(&mut st, 0, false), StaggerKind::Large);
        assert_eq!(st.effective_threshold(0), 150);
    }

    #[test]
    fn rule5_tail_cycle_breaks_reset_all_without_breaking_count() {
        let mut st = StaggerTracker::new([100; 8]);
        assert_eq!(st.effective_threshold(7), 100);
        assert_eq!(trigger_and_complete(&mut st, 7, false), StaggerKind::Small);
        assert_eq!(st.effective_threshold(7), 130);

        // Build partial damage on Head & Body, then trigger Tail Break Stage 1!
        st.on_damage(0, 70, false, false);
        st.on_damage(2, 80, false, false);
        let b1 = st.on_tail_stage(1, false).expect("stage 1 break");
        assert_eq!(b1.kind, StaggerKind::TailBreak1);
        assert_eq!(st.buildup, [0; 8]); // All parts reset!
        let act = st.begin_reaction(7, false);
        assert_eq!(act.kind, StaggerKind::TailBreak1);
        st.finish_reaction();
        // Tail escalation count (1 -> 1.3x) and cycle (next = Medium) MUST NOT be interrupted!
        assert_eq!(st.completions[7], 1);
        assert_eq!(st.effective_threshold(7), 130);
        assert_eq!(trigger_and_complete(&mut st, 7, false), StaggerKind::Medium);
        assert_eq!(st.effective_threshold(7), 150);

        // Trigger Tail Break Stage 2 (Sever)!
        st.on_damage(1, 50, false, false);
        let b2 = st.on_tail_stage(2, false).expect("stage 2 sever");
        assert_eq!(b2.kind, StaggerKind::TailSever);
        assert_eq!(st.buildup, [0; 8]);
        st.begin_reaction(7, false);
        st.finish_reaction();
        // Next normal tail stagger continues Small -> Medium cycle at 1.5x!
        assert_eq!(st.completions[7], 2);
        assert_eq!(st.effective_threshold(7), 150);
        assert_eq!(trigger_and_complete(&mut st, 7, false), StaggerKind::Small);
    }

    #[test]
    fn rule6_airborne_triggers_air_dunk_and_refreshes_part() {
        let mut st = StaggerTracker::new([100; 8]);
        let kind = trigger_and_complete(&mut st, 3, true);
        assert_eq!(kind, StaggerKind::AirDunk);
        assert_eq!(st.buildup[3], 0);
        assert_eq!(st.completions[3], 1);
    }
}
