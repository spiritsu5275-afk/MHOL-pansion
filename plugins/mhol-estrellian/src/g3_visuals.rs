//! Supplemental GU particles sampled against the evaluated em013 pose.
//! Original voice, steps, takeoff and impact events remain in port::EVENTS.
use super::*;
use mhgu_sdk::particle::Anchor;
use port::{FX_BLADE_HIT, FX_DOT, FX_DOT_L, FX_MOTES, FX_TRAIL};
// (first, last, stride, joint, bank route, size percent, minimum form, local reach)
type Cue = (u16, u16, u16, u16, usize, u16, u8, i16);
fn cues(clip: u16) -> &'static [Cue] {
    match clip {
        3 => &[(8, 8, 1, 59, 7, 80, 0, 0), (14, 14, 1, 71, 7, 80, 0, 0)],
        4 => &[
            (3, 3, 1, 20, 7, 80, 0, 0),
            (24, 24, 1, 32, 7, 80, 0, 0),
            (2, 36, 8, 12, FX_MOTES, 55, 1, 0),
        ],
        9 => &[(10, 10, 1, 45, FX_MOTES, 95, 1, 38)],
        11 => &[
            (110, 300, 22, 12, FX_DOT_L, 85, 1, 0),
            (304, 326, 7, 45, FX_MOTES, 90, 1, 28),
        ],
        12 => &[
            (66, 78, 6, 45, FX_DOT, 80, 1, 56),
            (75, 75, 1, 45, FX_BLADE_HIT, 51, 1, 72),
        ],
        13 => &[
            (32, 62, 6, 32, FX_TRAIL, 70, 1, 24),
            (46, 46, 1, 32, 8, 75, 0, 0),
            (52, 89, 6, 82, FX_DOT, 75, 1, 0),
        ],
        14 => &[
            (32, 62, 6, 20, FX_TRAIL, 70, 1, 24),
            (46, 46, 1, 20, 8, 75, 0, 0),
            (52, 89, 6, 82, FX_DOT, 75, 1, 0),
        ],
        15 => &[
            (53, 75, 10, 81, FX_DOT_L, 70, 1, 0),
            (71, 71, 1, 59, 7, 90, 0, 0),
        ],
        16 => &[
            (11, 91, 5, 82, FX_TRAIL, 88, 1, 20),
            (14, 80, 12, 80, FX_DOT, 74, 2, 0),
            (39, 39, 1, 71, 8, 88, 0, 0),
            (84, 84, 1, 59, 8, 88, 0, 0),
        ],
        17 => &[
            (69, 69, 1, 71, 8, 85, 0, 0),
            (80, 80, 1, 20, 8, 91, 0, 0),
            (80, 124, 5, 82, FX_TRAIL, 90, 1, 12),
            (76, 112, 12, 32, FX_DOT, 85, 2, 0),
        ],
        18 => &[
            (80, 124, 5, 82, FX_TRAIL, 90, 1, 12),
            (76, 112, 12, 20, FX_DOT, 85, 2, 0),
        ],
        19 => &[
            (105, 165, 10, 12, FX_MOTES, 85, 1, 0),
            (111, 187, 5, 82, FX_TRAIL, 105, 1, 16),
            (115, 164, 16, 32, 8, 85, 0, 0),
            (124, 164, 16, 20, 8, 85, 0, 0),
        ],
        20 => &[
            (3, 41, 10, 20, 8, 85, 0, 0),
            (8, 41, 10, 32, 8, 85, 0, 0),
            (14, 53, 6, 81, FX_TRAIL, 82, 1, 0),
        ],
        21 => &[
            (39, 39, 1, 71, 8, 105, 0, 0),
            (49, 89, 8, 82, FX_TRAIL, 90, 1, 0),
            (54, 100, 10, 45, FX_DOT_L, 88, 1, 40),
            (81, 81, 1, 32, 8, 110, 0, 0),
        ],
        22 => &[
            (72, 87, 7, 12, FX_MOTES, 80, 1, 0),
            (90, 190, 14, 82, FX_DOT, 90, 1, 0),
            (172, 201, 7, 20, FX_TRAIL, 72, 2, 0),
            (172, 201, 7, 32, FX_TRAIL, 72, 2, 0),
            (204, 204, 1, 20, 8, 120, 0, 0),
            (204, 204, 1, 32, 8, 120, 0, 0),
        ],
        23 => &[
            (34, 34, 1, 20, 8, 80, 0, 0),
            (34, 34, 1, 32, 8, 80, 0, 0),
            (38, 68, 10, 12, FX_MOTES, 65, 1, 0),
        ],
        24 => &[
            (54, 70, 8, 45, FX_DOT_L, 80, 1, 45),
            (74, 86, 6, 12, FX_MOTES, 90, 1, 0),
        ],
        26 | 34 => &[
            (9, 9, 1, 45, FX_MOTES, 70, 1, 0),
            (26, 26, 1, 20, 7, 75, 0, 0),
        ],
        27 | 28 | 35 | 37 | 38 => &[(12, 12, 1, 0, 8, 120, 0, 0)],
        29 => &[
            (47, 47, 1, 12, FX_MOTES, 115, 0, 0),
            (47, 47, 1, 0, 8, 135, 0, 0),
        ],
        45 | 46 => &[
            (16, 16, 1, 59, 7, 72, 0, 0),
            (62, 62, 1, 20, 8, 90, 0, 0),
            (62, 62, 1, 32, 8, 90, 0, 0),
        ],
        47 => &[
            (79, 103, 6, 45, FX_TRAIL, 62, 1, 64),
            (114, 133, 6, 45, FX_TRAIL, 62, 1, 64),
            (84, 84, 1, 32, 8, 82, 0, 0),
            (119, 119, 1, 20, 8, 82, 0, 0),
        ],
        _ => &[],
    }
}
#[inline(never)]
pub(super) fn emit(ctx: &MonsterContext<'_>, clip: u16, stage: u8, first: u16, frame: u16) {
    let missing = with_state(ctx, |s| s.missing).unwrap_or(0);
    for &(a, b, step, j, route, size, min, offset) in cues(clip) {
        if frame < a || first > b || stage < min {
            continue;
        }
        // If a render frame spans two cues in a trail, emit only the newest pose.
        let at = a + (frame.min(b) - a) / step * step;
        if at < first || ((80..=82).contains(&j) && ctx.tail_detached()) {
            continue;
        }
        let mask = match j {
            45 => 1,
            12 => 2,
            20 => 4,
            32 => 8,
            82 => 16,
            _ => 0,
        };
        let ground = matches!(route, 7 | 8);
        if !ground && missing & mask != 0 {
            continue;
        }
        let Some(m) = ctx.character().joint_transform(j) else {
            continue;
        };
        let mut position = [0.; 3];
        for i in 0..3 {
            position[i] = m[12 + i] + m[i] * f32::from(offset);
        }
        if !position.iter().all(|v| v.is_finite()) {
            continue;
        }
        if ground {
            let Some(y) = ctx
                .character()
                .floor_at([position[0], position[1] + 100., position[2]])
            else {
                continue;
            };
            if !y.is_finite() || (position[1] - y).abs() > 450. {
                continue;
            }
            position[1] = y + 6.;
        }
        let scale = size as f32 * if !ground && stage == 2 { 0.0115 } else { 0.01 };
        unsafe {
            port::effects().emit(
                route,
                Anchor::ScaledWorld {
                    position,
                    angles: [0, ctx.yaw(), 0],
                    scale,
                },
            );
        }
    }
}
