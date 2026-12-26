// Host-only OL decider. A yielding leaf resumes when GU finishes its action.
// The wire action is the sole input needed by other clients.
#[derive(Clone, Copy)]
enum Field {
    Change,
    Air,
    Range,
    Angry,
    Disturb,
    Count,
    AngleDeg,
    Horn,
    Difficulty,
    Near,
    Energy,
}
#[derive(Clone, Copy)]
enum Leaf {
    Ok,
    Fail,
    Turn,
    Lift,
    Land,
    ClearCount,
    ClearMode,
    ClearDistract,
    Increment,
    ChangeMode,
    Distract,
    Airborne,
    Discharge,
    ShortDash,
    LongDash,
    Gun,
    Drill,
    Quick,
    Single,
    Double,
    Triple,
    Jump,
    TrapJump,
    AirSlash,
    Sweep,
}
#[derive(Clone, Copy)]
enum Node {
    Seq(&'static [u16]),
    Select(&'static [u16]),
    Random(&'static [u16]),
    Not(u16),
    Eq(Field, i16),
    Lt(Field, i16),
    Gt(Field, i16),
    Charge(u16),
    Play(u8),
    Native(Leaf),
}
use Field::*;
use Leaf::*;
use Node::*;
include!("ol_nodes.rs");

#[derive(Clone, Copy, Default)]
struct Frame {
    id: u16,
    remaining: u16,
}
#[derive(Default)]
pub struct Planner {
    stack: [Frame; 32],
    len: usize,
    seed: u32,
    count: u8,
    disturb: u8,
    charge: u16,
    change: bool,
    near: bool,
    pending: u8,
    retry: bool,
    returning: bool,
    before: bool,
    switched: bool,
    last_melee: bool,
}
#[derive(Clone, Copy)]
pub struct Input {
    pub scarlet: bool,
    pub angry: bool,
    pub air: bool,
    pub horn: u8,
    pub distance: f32,
    pub diff: i16,
    pub difficulty: u8,
}
impl Input {
    // OL measures metres and positive angles to the right. Retargeted
    // GU clips use cm, with positive yaw for the left turn.
    fn angle(self) -> f32 {
        -(self.diff as f32) * 360. / 65536.
    }
    fn turn(self) -> u8 {
        let a = self.angle();
        let side = |l, r| if a < 0. { l } else { r };
        match (self.air, a.abs() as u16) {
            (true, 136..) => side(78, 80),
            (true, _) => side(76, 77),
            (false, 136..) => side(60, 61),
            (false, 68..) => side(58, 59),
            (false, _) => side(72, 73),
        }
    }
}
impl Planner {
    pub fn interrupt(&mut self, reset_mode: bool) {
        self.len = 0;
        self.returning = false;
        self.pending = 0;
        self.retry = false;
        self.switched = false;
        if reset_mode {
            self.count = 0;
            self.change = false;
            self.disturb = 0;
        }
    }
    pub fn active(&self) -> bool {
        self.len != 0
    }
    pub fn complete(&mut self, id: u8, air: bool) {
        if self.pending != id {
            return;
        }
        self.pending = 0;
        if air != self.before {
            self.count = 0;
            self.change = false;
        }
        if matches!(id,7..=14|26..=36|42..=55|97..=105|107..=116|119|123..=125) {
            self.last_melee = matches!(id, 36 | 49 | 97 | 115);
        }
        self.returning = !self.retry;
        self.retry = false;
    }
    fn value(&self, f: Field, i: Input) -> f32 {
        match f {
            Air => i.air as u8 as f32,
            Angry => i.angry as u8 as f32,
            Change => self.change as u8 as f32,
            Count => self.count as f32,
            Disturb => self.disturb as f32,
            Range => i.distance / 100.,
            AngleDeg => i.angle(),
            Horn => i.horn as f32,
            Near => self.near as u8 as f32,
            Energy => self.charge as f32,
            Difficulty => i.difficulty as f32,
        }
    }
    fn random(&mut self, n: u32) -> u32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        ((self.seed as u64 * n as u64) >> 32) as u32
    }
    fn push(&mut self, id: u16) {
        let n = match TREE[id as usize] {
            Seq(x) | Select(x) | Random(x) => x.len(),
            Not(_) => 1,
            _ => 0,
        };
        self.stack[self.len] = Frame {
            id,
            remaining: ((1u32 << n) - 1) as u16,
        };
        self.len += 1;
    }
    fn emit(&mut self, id: u8, i: Input, retry: bool) -> u8 {
        self.pending = id;
        self.before = i.air;
        self.retry = retry;
        id
    }
    // GU-specific leaves implement OL's movement queries and sequences.
    // An intermediate action returns to the same leaf to re-sample distance.
    fn stage(&mut self, i: Input, id: u8) -> Result<bool, u8> {
        self.switched = true;
        Err(self.emit(id, i, true))
    }
    fn native(&mut self, leaf: Leaf, i: Input) -> Result<bool, u8> {
        let air = i.air;
        let a = i.angle();
        let aim = a.abs() > 60.;
        let again = self.switched;
        self.switched = false;
        let act = match leaf {
            Ok => return Result::Ok(true),
            Airborne if air => return Result::Ok(true),
            Airborne => 3,
            ShortDash | LongDash => {
                self.near = matches!(leaf, ShortDash);
                return Result::Ok(true);
            }
            Fail => return Result::Ok(false),
            Sweep
                if air
                    || i.horn >= 2
                    || (i.horn > 0 && a.abs() > 60.)
                    || self.last_melee
                    || i.distance > (if i.scarlet { 700. } else { 600. })
                    || self.random(3) != 0 =>
            {
                return Result::Ok(false);
            }
            Sweep if a.abs() <= 60. => {
                if i.angry {
                    115
                } else {
                    97
                }
            }
            Sweep => {
                if i.scarlet {
                    49
                } else {
                    36
                }
            }
            Increment => {
                self.count = self.count.saturating_add(1);
                return Result::Ok(true);
            }
            Distract => {
                self.disturb = self.disturb.saturating_add(1);
                return Result::Ok(true);
            }
            ClearDistract => {
                self.disturb = 0;
                return Result::Ok(true);
            }
            ClearMode => {
                self.change = false;
                return Result::Ok(true);
            }
            ChangeMode => {
                self.change = true;
                return Result::Ok(true);
            }
            ClearCount => {
                self.count = 0;
                return Result::Ok(true);
            }
            Turn if a.abs() <= 30. => return Result::Ok(true),
            Turn => i.turn(),
            Land => 4,
            Lift => 3,
            Discharge => {
                self.charge = 0;
                return Result::Ok(true);
            }
            Gun if a.abs() >= 45. && !again => return self.stage(i, i.turn()),
            Gun => {
                if i.angry {
                    125
                } else {
                    29
                }
            }
            Quick => {
                if air {
                    101
                } else {
                    112
                }
            }
            Drill if a.abs() > 30. && !again => return self.stage(i, i.turn()),
            Drill if !air => 119,
            Drill if self.count >= if i.angry { 3 } else { 2 } => 109,
            Drill => 100,
            Single => {
                if a.abs() < 90. {
                    8
                } else {
                    100
                }
            }
            Double => {
                if a.abs() < 90. {
                    9
                } else {
                    114
                }
            }
            Triple => {
                if a.abs() < 90. {
                    10
                } else {
                    11
                }
            }
            Jump | TrapJump if air => return Result::Ok(false),
            TrapJump if aim && !again => return self.stage(i, i.turn()),
            TrapJump => 54,
            Jump => 53,
            AirSlash if !air => return Result::Ok(false),
            AirSlash if a < -150. => 104,
            AirSlash if a > 150. => 105,
            AirSlash if a.abs() > 30. && !again => return self.stage(i, i.turn()),
            AirSlash => 55,
        };
        Err(self.emit(act, i, false))
    }
    #[inline(never)]
    pub fn next(&mut self, i: Input, seed: u32) -> u8 {
        if self.pending != 0 {
            return self.pending;
        }
        if self.seed == 0 {
            self.seed = seed.max(1);
            self.charge = INITIAL;
        }
        let mut last = if core::mem::take(&mut self.returning) {
            self.len = self.len.saturating_sub(1);
            Some(true)
        } else {
            None
        };
        let mut started = false;
        // A bounded iterative walk keeps XML nesting off the GU thread stack.
        for _ in 0..2048 {
            if self.len == 0 {
                if started {
                    break;
                }
                self.push(ROOTS[2 * i.scarlet as usize + i.angry as usize]);
                last = None;
                started = true;
            }
            let k = self.len - 1;
            let f = self.stack[k];
            let op = TREE[f.id as usize];
            let ok = match op {
                Seq(xs) | Select(xs) | Random(xs) => {
                    let seq = matches!(op, Seq(_));
                    if last == Some(!seq) {
                        !seq
                    } else if f.remaining == 0 {
                        seq
                    } else {
                        let mut bits = f.remaining;
                        if matches!(op, Random(_)) {
                            for _ in 0..self.random(bits.count_ones()) {
                                bits &= bits - 1;
                            }
                        }
                        let j = bits.trailing_zeros() as usize;
                        self.stack[k].remaining &= !(1 << j);
                        self.push(xs[j]);
                        last = None;
                        continue;
                    }
                }
                Not(id) => {
                    if let Some(b) = last {
                        !b
                    } else {
                        self.push(id);
                        continue;
                    }
                }
                Eq(key, v) => self.value(key, i) == v as f32,
                Lt(key, v) => self.value(key, i) < v as f32,
                Gt(key, v) => self.value(key, i) > v as f32,
                Charge(v) => {
                    self.charge = (self.charge + v).min(MAX_CHARGE);
                    true
                }
                Play(id) => return self.emit(id, i, false),
                Native(leaf) => match self.native(leaf, i) {
                    Result::Ok(b) => b,
                    Err(id) => return id,
                },
            };
            self.len -= 1;
            last = Some(ok);
        }
        // No eligible attack, e.g. an exact sector boundary or an interrupted
        // target. Reacquire without forcing a damaging move.
        self.interrupt(false);
        let id = if i.angle().abs() > 30. {
            i.turn()
        } else if i.air {
            37
        } else {
            67
        };
        self.emit(id, i, false)
    }
}
