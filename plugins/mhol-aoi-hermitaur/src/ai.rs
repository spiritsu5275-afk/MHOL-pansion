//! OL combat selector. A suspended actor owns its PC, timers and blackboard.
//! Only the host draws choices. A GU action ID also carries the speed mode.
#[derive(Clone, Copy)]
enum Op {
    End,
    Angle,
    Angry,
    AttackPeriod,
    BrokenShell,
    Difficulty,
    Dig,
    DigPeriod,
    Distance,
    DrawAttackNum,
    Face,
    Knight,
    Play,
    Rand,
    Rush,
    SetAttackPeriod,
    SetDigPeriod,
    SetShellType,
    ShellType,
    Strafe,
    Surface,
    Protect,
    Wait,
    Awe,
    BrokenPartLv,
    DecAwe,
    DecDrillTime,
    DrawDrillTime,
    DrillTime,
    Part,
    Ready,
    RoundThumpAvailable,
    Run,
    SetAwe,
    SetRoundThumpAvailable,
    Drill,
}
use Op::*;
#[derive(Clone, Copy)]
struct Inst(Op, i32, i32, u16, u16);
struct Tree {
    entry: u16,
    awe: i32,
    initial: i32,
    skill: i32,
    angry: i32,
    move_timeout: i32,
    turn: i32,
    sprint: i32,
    run: i32,
    code: &'static [Inst],
    choices: &'static [(u16, u16)],
    actions: &'static [(u16, bool)],
}
include!("tree_data.rs");

pub const REST: u8 = 130;
pub const TURN_LEFT: u8 = 131;
pub const TURN_RIGHT: u8 = 132;
pub const UNDER: u8 = 133;
pub const RAGE: u8 = 134;
const BASE: u8 = 149;
pub fn action(k: usize, slot: u8) -> Option<(u16, bool)> {
    TREES[k]
        .actions
        .get(slot.checked_sub(BASE)? as usize)
        .copied()
}
#[derive(Clone, Copy)]
pub struct Sense {
    pub cm: f32,
    pub angle: f32,
    pub angry: bool,
    pub parts: [i32; 2],
    pub difficulty: i32,
}
#[derive(Default)]
pub struct State {
    seed: u32,
    pc: u16,
    active: bool,
    attack: i32,
    num: i32,
    dig: i32,
    pub shell: i32,
    pub broken: bool,
    pub immune: bool,
    pub routes: [bool; 2],
    pub buried: bool,
    since_roof: u8,
    bonus_roof: bool,
    saved_period: i32,
    awe: i32,
    part: i32,
    drills: i32,
    available: bool,
    cool: f32,
    pub was_angry: bool,
    moving: u16,
    elapsed: f32,
    limit: f32,
    pub offset: i32,
    pub speed: f32,
    #[cfg(test)]
    overflow: usize,
}
impl State {
    pub fn cancel(&mut self) {
        self.pc = 0;
        self.active = false;
        self.bonus_roof = false;
        self.buried = false;
        self.immune = false;
        self.moving = 0;
        self.elapsed = 0.;
    }
    pub fn tick(&mut self, dt: f32, angry: bool) {
        self.cool += dt;
        self.elapsed += dt;
        self.was_angry |= angry;
    }
    pub fn rate(&self, k: usize, angry: bool) -> f32 {
        let t = &TREES[k];
        if k == 1 {
            return if angry { 1.42 } else { 1.12 };
        }
        let percent = if angry {
            t.angry
        } else if self.was_angry {
            if k == 2 {
                70
            } else {
                match self.shell {
                    2 => 110,
                    3 => 90,
                    _ => t.skill,
                }
            }
        } else {
            t.skill
        };
        percent as f32 / 100.
    }
    fn draw(&mut self, n: u32) -> u32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        ((x as u64 * n as u64) >> 32) as u32
    }
    fn pick(&mut self, choices: &[(u16, u16)]) -> u16 {
        let mut draw = self.draw(choices.iter().map(|c| c.0 as u32).sum());
        for &(weight, dest) in choices {
            if draw < weight as u32 {
                return dest;
            }
            draw -= weight as u32;
        }
        0
    }
    pub fn moving(&self) -> bool {
        self.moving != 0
    }
    // Check locomotion filters every scene update, including during a looping clip.
    pub fn stopped(&mut self, k: usize, p: Sense, wall: bool) -> bool {
        if !self.moving() {
            return false;
        }
        let Inst(op, _, z, yes, no) = TREES[k].code[self.moving as usize];
        let close = p.cm < self.limit;
        let timeout = match op {
            Wait => self.limit,
            Face => match z {
                1 => 15.,
                0 => 120.,
                _ => z as f32,
            },
            Rush => TREES[k].move_timeout as f32,
            Strafe => {
                if k == 2 {
                    28.
                } else {
                    48.
                }
            }
            Knight => 120.,
            Run => 360.,
            Dig if k != 2 => 180.,
            _ => 300.,
        };
        let done = self.elapsed >= timeout;
        let off = p.angle.abs();
        let stop = match op {
            Face => {
                done || ((((p.angle - self.offset as f32) + 540.) % 360.) - 180.).abs()
                    <= self.limit
            }
            Wait => done,
            Strafe => done || close || wall || (p.angle - self.offset as f32).abs() > 100.,
            Run | Rush => done || close || wall || off > 60.,
            _ => done || close || wall,
        };
        if stop {
            self.pc = if matches!(op, Run) && !close { no } else { yes };
            self.moving = 0;
        }
        stop
    }
    pub fn next(&mut self, k: usize, p: Sense, seed: u32) -> u8 {
        let t = &TREES[k];
        if self.seed == 0 {
            self.seed = seed.max(1);
            self.awe = t.awe;
            self.num = t.initial;
            if self.shell == 0 {
                self.shell = 3;
            }
            self.available = true;
        }
        for _ in 0..256 {
            if !self.active {
                self.active = true;
                self.pc = t.entry;
                // Use the actual OL roof subtree and its full fall chain.
                // Bound the wait even if all previous random rolls missed.
                if k < 2 && !self.broken && self.since_roof >= 3 && self.routes[0] {
                    if let Some(at) = t
                        .code
                        .iter()
                        .position(|v| matches!(v, Inst(Surface, 1, ..)))
                    {
                        self.pc = at as u16;
                        self.bonus_roof = true;
                        self.saved_period = self.attack;
                    }
                }
            }
            let pc = self.pc;
            let Inst(op, x, z, yes, no) = t.code[pc as usize];
            self.pc = yes;
            let threshold = if matches!(op, AttackPeriod) && x == -1 {
                self.num
            } else {
                x
            };
            let jump = |v: f32| {
                if match z {
                    -1 => v < threshold as f32,
                    1 => v > threshold as f32,
                    _ => v == threshold as f32,
                } {
                    yes
                } else {
                    no
                }
            };
            match op {
                End => {
                    if self.bonus_roof {
                        self.attack = self.saved_period;
                        self.cancel();
                        continue;
                    }
                    self.since_roof = self.since_roof.saturating_add(1);
                    self.attack = self.attack.saturating_add(1);
                    if k == 0 {
                        self.dig = self.dig.saturating_add(1)
                    }
                    self.cancel();
                }
                Play => {
                    let clip = t.actions[x as usize].0;
                    if k == 2 {
                        if matches!(clip, 37 | 39) {
                            self.buried = true;
                        }
                        if matches!(clip, 30 | 56 | 103 | 127) {
                            self.buried = false;
                        }
                    }
                    return BASE + x as u8;
                }
                Rand => self.pc = self.pick(&t.choices[x as usize..(x + z) as usize]),
                Distance => self.pc = jump(p.cm),
                Angle => self.pc = jump(p.angle * 10.),
                Angry => self.pc = jump(p.angry as i32 as f32),
                Difficulty => self.pc = jump(p.difficulty as f32),
                AttackPeriod => self.pc = jump(self.attack as f32),
                DigPeriod => self.pc = jump(self.dig as f32),
                ShellType => self.pc = jump(self.shell as f32),
                BrokenShell => {
                    self.pc = if self.broken && self.shell == x {
                        yes
                    } else {
                        no
                    }
                }
                Protect => self.immune = x != 0,
                Surface => {
                    if self.routes[(x - 1) as usize] {
                        if x == 1 {
                            self.since_roof = 0;
                        }
                        return 134 + x as u8;
                    }
                    self.pc = no;
                }
                Awe => self.pc = jump(self.awe as f32),
                DrillTime => self.pc = jump(self.drills as f32),
                Part => self.part = p.parts[x as usize],
                BrokenPartLv => self.pc = jump(self.part as f32),
                RoundThumpAvailable => self.pc = jump(self.available as i32 as f32),
                Ready => self.pc = if self.cool >= x as f32 { yes } else { no },
                SetRoundThumpAvailable => {
                    self.available = x != 0;
                    if !self.available {
                        self.cool = 0.
                    }
                }
                SetAttackPeriod => self.attack = x,
                SetDigPeriod => self.dig = x,
                SetShellType => {
                    self.shell = x;
                    self.broken = false;
                }
                SetAwe => self.awe = x,
                DecAwe => self.awe = self.awe.saturating_sub(1),
                DecDrillTime => self.drills -= 1,
                DrawAttackNum => self.num = x + self.draw((1 + z - x) as u32) as i32,
                DrawDrillTime => self.drills = x + self.draw((1 + z - x) as u32) as i32,
                Face | Wait | Dig | Drill | Run | Rush | Strafe | Knight => {
                    // A new decision after a completed strafe must attack, even
                    // when playback at rage speed finished before timeout.
                    if matches!(op, Strafe) && self.moving == pc {
                        self.moving = 0;
                        continue;
                    }
                    if self.moving != pc {
                        self.moving = pc;
                        self.elapsed = 0.;
                        self.offset = 0;
                        self.speed = 0.;
                        self.limit = match op {
                            Face => {
                                self.offset = x;
                                self.speed = match z {
                                    1 => 720.,
                                    0 => t.turn as f32,
                                    _ => 120.,
                                };
                                match z {
                                    0 | 1 => 2.,
                                    _ if x == 180 && z == 60 => 5.,
                                    _ => 30.,
                                }
                            }
                            Wait => x as f32,
                            Dig | Drill => {
                                self.speed = if k == 2 { 120. } else { 180. };
                                let range = if matches!(op, Drill) {
                                    (if self.drills < 2 { x } else { z })
                                        + if p.difficulty == 1 { 50 } else { 0 }
                                } else if (k == 0 && p.angry) || self.draw(2) != 0 {
                                    z
                                } else {
                                    x
                                };
                                range as f32
                            }
                            Strafe => {
                                let c = t.actions[t.code[x as usize].1 as usize].0;
                                self.offset = if c == 78 || c == 61 { 90 } else { -90 };
                                self.speed = if k == 2 { t.run as f32 } else { 90. };
                                z as f32
                            }
                            Knight => {
                                self.speed = 25.;
                                1000.
                            }
                            Run => {
                                self.speed = 12.;
                                400.
                            }
                            _ => {
                                self.speed = t.sprint as f32;
                                z as f32
                            }
                        };
                    }
                    if self.stopped(k, p, false) {
                        continue;
                    }
                    self.pc = pc;
                    return match op {
                        Face => {
                            if ((p.angle - self.offset as f32 + 540.) % 360.) < 180. {
                                TURN_LEFT
                            } else {
                                TURN_RIGHT
                            }
                        }
                        Wait | Dig | Drill => UNDER,
                        _ => BASE + t.code[x as usize].1 as u8,
                    };
                }
            }
        }
        #[cfg(test)]
        {
            self.overflow += 1;
        }
        self.cancel();
        REST
    }
}

#[cfg(test)]
#[path = "ai_tests.rs"]
mod tests;
