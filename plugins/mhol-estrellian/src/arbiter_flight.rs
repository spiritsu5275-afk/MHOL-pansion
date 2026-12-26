//! MHOL m028_u02 group orders. Positions are GU centimetres, time is in 60 Hz scene frames.
pub type Pos = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    Direct(Pos),
    Point(Pos, u16),
    Hunter(u8, u16),
}

// CryEngine local (right, forward, up) -> GU (-right, up, forward).
// Only tags consumed by Attack_StrikeDirect are sent. e/f/g keep following.
pub fn offsets(slot: u8) -> &'static [Pos] {
    match slot {
        131 => &[[380., 0., 270.]],
        132 => &[[-380., 0., 270.]],
        134 => &[[-100., 0., 900.]],
        135 => &[[100., 0., 900.]],
        136 => &[[500., 0., 2400.]],
        139 => &[[-380., 0., 580.], [550., 0., 700.]],
        152 => &[[-350., 0., -280.], [270., 0., 350.]],
        153 => &[[-350., 0., -1700.]], // tag b alone
        158 => &[[-200., 0., 1300.], [300., 0., 1900.], [-100., 0., 2500.]],
        _ => &[],
    }
}

pub fn distance(a: Pos, b: Pos) -> f32 {
    let [x, y, z] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    libm::sqrtf(x * x + y * y + z * z)
}

// Include melee hunters in the distance-sorted volley assignments.
pub fn targets(origin: Pos, hunters: [Option<Pos>; 4], primary: Option<u8>) -> [Option<u8>; 4] {
    let mut out = [None; 4];
    let mut distances = [f32::INFINITY; 4];
    let mut nearest = None;
    let mut best = f32::INFINITY;
    for (i, p) in hunters.iter().enumerate() {
        let Some(p) = p else { continue };
        let d = distance(origin, *p);
        if d < best {
            nearest = Some(i as u8);
            best = d;
        }
        if !(0.0..=10000.0).contains(&d) {
            continue;
        }
        let mut k = 3;
        while k > 0 && d < distances[k - 1] {
            distances[k] = distances[k - 1];
            out[k] = out[k - 1];
            k -= 1;
        }
        distances[k] = d;
        out[k] = Some(i as u8);
    }
    if out[0].is_none() {
        out[0] = primary
            .filter(|&i| hunters.get(i as usize).is_some_and(Option::is_some))
            .or(nearest);
    }
    out
}

pub fn strike_clip(roll: u32) -> u16 {
    match roll % 100 {
        0..=34 => 9,
        35..=69 => 10,
        _ => 11,
    }
}

impl Order {
    pub fn clip(self) -> u16 {
        match self {
            Self::Direct(_) => 11,
            Self::Point(_, c) | Self::Hunter(_, c) => c,
        }
    }
    pub fn windup(self) -> f32 {
        match self {
            Self::Direct(_) => 0.276 * 60.,
            _ => 46.,
        }
    }
    pub fn timeout(self) -> f32 {
        match self {
            Self::Direct(_) => 60.,
            _ => 300.,
        }
    }
    pub fn turn(self) -> f32 {
        match self {
            Self::Point(..) => 500.,
            _ => 400.,
        }
    }
    pub fn destination(self, hunters: [Option<Pos>; 4]) -> Option<Pos> {
        match self {
            Self::Hunter(i, _) => hunters.get(i as usize).copied().flatten(),
            Self::Point(p, _) | Self::Direct(p) => Some(p),
        }
    }
    // MoveSpeed's middle component is used as acceleration. Integrate in
    // seconds, limiting the last step at the destination to prevent overshoot.
    pub fn travel(self, age: f32, dt: f32) -> f32 {
        let accel = match self {
            Self::Point(..) => 70.,
            _ => 80.,
        };
        let a = age.min(self.timeout());
        let b = (age + dt).min(self.timeout());
        0.5 * accel * 100.0 * (b * b - a * a) / 3600.
    }
}

pub fn approach(from: Pos, to: Pos, step: f32) -> Pos {
    let k = (step / distance(from, to).max(0.001)).clamp(0., 1.);
    core::array::from_fn(|i| from[i] + (to[i] - from[i]) * k)
}

// PursuitAndFollowTarget.xml. Switch to float inside 3 m, resume pursuit outside 8 m.
pub fn follow(pursuing: &mut bool, d: f32) -> f32 {
    if d <= 300. {
        *pursuing = false;
    }
    if d > 800. {
        *pursuing = true;
    }
    let speed = if *pursuing {
        (d * 0.025).clamp(12., 20.)
    } else {
        (d * 0.02).clamp(1., 9.)
    };
    speed * 100. / 60.
}

#[derive(Clone, Copy, Default)]
pub struct Burst {
    pub age: f32,
}

impl Burst {
    // destroy: visual at 0.05 s, attack 21030 from 0.10 through 0.25 s.
    // GU row 2 lasts 12 frames. Offset by 3 plus any crossing overshoot.
    pub fn tick(&mut self, dt: f32) -> (bool, Option<f32>, bool) {
        let old = self.age;
        self.age += dt;
        let crossed = |t| old < t && self.age >= t;
        (
            crossed(3.),
            crossed(6.).then_some(3. + self.age - 6.),
            self.age >= 1.5853335 * 60.,
        )
    }
}
