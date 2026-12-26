//! Host-owned hunter priority and validated Frozen Seaway 6 geometry (GU cm).
include!("terrain_data.rs");
type Point = [f32; 3];
pub fn initial_shell(mut seed: u32) -> i32 {
    seed ^= seed >> 16;
    seed = seed.wrapping_mul(0x7feb352d);
    seed ^= seed >> 15;
    match seed % 10 {
        0 => 1,
        1 => 2,
        _ => 3,
    }
}
#[derive(Default)]
pub struct Threat {
    score: [f32; 4],
    lock: Option<usize>,
    hold: f32,
}
impl Threat {
    pub fn add(&mut self, i: usize, damage: i32) {
        self.score[i] += damage as f32;
    }
    pub fn guard(&mut self, i: usize) {
        if self.lock.is_none() {
            self.lock = Some(i);
            self.hold = 180.;
        }
    }
    pub fn unlock(&mut self) {
        self.lock = None;
        self.hold = 0.;
    }
    pub fn advance(&mut self, dt: f32, live: &[Option<Point>; 4]) {
        self.hold -= dt;
        if self.hold <= 0. || self.lock.is_some_and(|i| live[i].is_none()) {
            self.unlock();
        }
        for (i, p) in live.iter().enumerate() {
            self.score[i] = if p.is_none() {
                0.
            } else {
                (self.score[i] * (1. - dt / 900.) - dt / 60.).max(0.)
            };
        }
    }
    pub fn preferred(&self, live: &[Option<Point>; 4]) -> Option<usize> {
        if let Some(i) = self.lock
            && live[i].is_some()
        {
            return Some(i);
        }
        (0..4)
            .filter(|&i| live[i].is_some() && self.score[i] > 0.)
            .max_by(|&i, &j| self.score[i].total_cmp(&self.score[j]))
    }
}
pub fn dist(a: Point, b: Point) -> f32 {
    let x = a[0] - b[0];
    let z = a[2] - b[2];
    x * x + z * z
}
pub fn mix(a: Point, b: Point, t: f32) -> Point {
    core::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}
fn closest<const N: usize>(pos: Point, rows: &[[i16; N]], max: f32) -> Option<([i16; N], Point)> {
    let mut best = max * max;
    let mut chosen = None;
    for &row in rows {
        let point = [row[0] as f32, row[1] as f32, row[2] as f32];
        let d = dist(point, pos);
        if d <= best && (point[1] - pos[1]).abs() < 350. {
            best = d;
            chosen = Some((row, point));
        }
    }
    chosen
}
#[derive(Clone, Copy)]
pub struct Flight {
    pub side: bool,
    pub floor: Point,
    pub anchor: Point,
    pub age: f32,
    pub stall: f32,
    pub best_dist: f32,
    pub lifted: bool,
    pub yaw: u16,
}
impl Flight {
    pub fn plan(pos: Point, side: bool) -> Option<Self> {
        let (floor, anchor) = if side {
            let (r, pt) = closest(pos, SIDE, 2500.)?;
            (pt, [r[3] as f32, r[4] as f32, r[5] as f32])
        } else {
            let (r, pt) = closest(pos, TOP, 3200.)?;
            // Already under the validated cave roof: jump straight up without an approach run.
            if dist(pt, pos) <= 220. * 220. {
                (pos, [pos[0], r[3] as f32, pos[2]])
            } else {
                (pt, [pt[0], r[3] as f32, pt[2]])
            }
        };
        Some(Self {
            side,
            floor,
            anchor,
            age: 0.,
            stall: 0.,
            best_dist: f32::INFINITY,
            lifted: false,
            yaw: 0,
        })
    }
    // Reject moves off the audited patch and over sudden ceiling steps.
    pub fn dash(&mut self, delta: Point) -> bool {
        let next = core::array::from_fn(|j| self.floor[j] + delta[j]);
        let Some((row, ground)) = closest(next, TOP, 110.) else {
            return false;
        };
        if (self.anchor[1] - row[3] as f32).abs() > 120. {
            return false;
        }
        self.floor = [next[0], ground[1], next[2]];
        self.anchor = [next[0], row[3] as f32, next[2]];
        true
    }
    pub fn pose(&mut self, k: usize, clip: u16, t: f32) -> (Point, bool) {
        let t = t.clamp(0., 1.);
        let ease = t * t * (3. - 2. * t);
        let side_jump = if k == 0 { 85 } else { 86 };
        let frac = if self.side {
            if clip == side_jump {
                ease
            } else if clip == 113 {
                1. - ease
            } else {
                1.
            }
        } else {
            match clip {
                64 | 28 => 0.,
                27 => ease,
                32 => 1. - ease,
                _ => 1.,
            }
        };
        self.lifted = frac > 0. || (!self.side && clip == 27) || (self.side && clip == side_jump);
        let mut point = mix(self.floor, self.anchor, frac);
        // The original clips already turn the skeleton upside down. Match
        // the authored BD00 translations at the JumpEnd and FallStart seams.
        if !self.side {
            if clip == 27 {
                point[1] -= 727. * ease;
            }
            if clip == 32 {
                point[1] += 252. * ease - 807. * (1. - ease);
            }
        }
        let landed = if self.side {
            clip == 113 && t >= 1.
        } else {
            clip == 28 && t >= 1.
        };
        (point, landed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn land() {
        for (side, count) in [(false, TOP.len()), (true, SIDE.len())] {
            for i in 0..count {
                let p = if side { &SIDE[i][..3] } else { &TOP[i][..3] };
                let pt = [p[0] as f32, p[1] as f32, p[2] as f32];
                let mut f = Flight::plan(pt, side).unwrap();
                let sp = if side { 1 } else { 0 };
                assert_eq!(f.pose(sp, if side { 86 } else { 27 }, 0.).0, pt);
                let (q, _) = f.pose(sp, if side { 94 } else { 79 }, 1.);
                assert!(q[1] > pt[1] + 500.);
                assert!(!f.dash([100000., 0., 0.]));
                let (end, done) = f.pose(sp, if side { 113 } else { 28 }, 1.);
                assert!(done && dist(end, pt) < 0.01);
            }
        }
        assert!(Flight::plan([99999.; 3], false).is_none());
        println!("{} roof / {} wall returns", TOP.len(), SIDE.len());
    }
    #[test]
    fn roster() {
        let mut h = Threat::default();
        let mut live = [Some([0.; 3]); 4];
        h.add(1, 50);
        h.add(2, 180);
        assert_eq!(h.preferred(&live), Some(2));
        h.guard(3);
        h.guard(1);
        assert_eq!(h.preferred(&live), Some(3));
        live[3] = None;
        h.advance(1., &live);
        assert_eq!(h.preferred(&live), Some(2));
        h.advance(1., &[None; 4]);
        assert!(h.preferred(&live).is_none());
    }
}
