use super::*;
fn observe(cm: f32, angle: f32) -> Sense {
    Sense {
        cm,
        angle,
        angry: false,
        parts: [0; 2],
        difficulty: 3,
    }
}
fn play_from(k: usize, op: fn(Op) -> bool) -> State {
    let mut s = State::default();
    s.next(k, observe(520., 0.), 239);
    s.cancel();
    s.pc = TREES[k].code.iter().position(|x| op(x.0)).unwrap() as u16;
    s.active = true;
    s
}
#[test]
fn guard_reads_current_angle() {
    let t = &TREES[2];
    for (angle, clip) in [(0., 100), (-80., 134), (100., 135), (-155., 99), (155., 99)] {
        let mut p = observe(220., 0.);
        p.difficulty = 1;
        for (i, ins) in t.code.iter().enumerate() {
            if matches!(ins.0, Play) && t.actions[ins.1 as usize].0 == 98 {
                let mut s = State {
                    active: true,
                    pc: i as u16,
                    ..Default::default()
                };
                assert_eq!(action(2, s.next(2, p, 7)).unwrap().0, 98);
                let slot = s.next(2, Sense { angle, ..p }, 7);
                assert_eq!(action(2, slot).unwrap().0, clip, "PC {i} at {angle}");
            }
        }
    }
}
#[test]
fn locomotion() {
    let mut s = play_from(0, |o| matches!(o, Knight));
    let p = observe(1500., 0.);
    assert_eq!(action(0, s.next(0, p, 1)).unwrap().0, 119);
    s.tick(119., false);
    assert!(!s.stopped(0, p, false));
    s.tick(1., false);
    assert!(s.stopped(0, p, false));
    assert_eq!(action(0, s.next(0, p, 1)).unwrap().0, 120);
    for (cm, angle, clip) in [
        (390., -40., 35),
        (390., 40., 36),
        (800., 70., 36),
        (800., -70., 35),
    ] {
        let mut s = play_from(2, |o| matches!(o, Run));
        assert_eq!(action(2, s.next(2, p, 1)).unwrap().0, 2);
        let q = observe(cm, angle);
        assert!(s.stopped(2, q, false));
        assert_eq!(action(2, s.next(2, q, 1)).unwrap().0, clip);
    }
    let mut s = play_from(0, |o| matches!(o, Dig));
    assert_eq!(s.next(0, p, 1), UNDER);
    assert!(s.stopped(0, p, true));
    s.cancel();
    assert!(!s.active && !s.moving() && s.pc == 0);
}
#[test]
fn selectors() {
    for t in &TREES {
        for &Inst(op, x, z, yes, no) in t.code {
            assert!((yes as usize) < t.code.len() && (no as usize) < t.code.len());
            match op {
                Rand => {
                    let c = &t.choices[x as usize..(x + z) as usize];
                    let mut s = State {
                        seed: 123,
                        ..Default::default()
                    };
                    assert!(c.iter().all(|&(w, d)| w > 0 && (d as usize) < t.code.len()));
                    let sum = c.iter().map(|pair| pair.0 as usize).sum::<usize>();
                    let mut counts = std::collections::HashMap::new();
                    for _ in 0..20000 {
                        *counts.entry(s.pick(c)).or_insert(0usize) += 1;
                    }
                    for &(_, d) in c {
                        let w = c
                            .iter()
                            .filter(|v| v.1 == d)
                            .map(|v| v.0 as usize)
                            .sum::<usize>();
                        assert!(counts[&d].abs_diff(20000 * w / sum) < 400)
                    }
                }
                Play => assert!((x as usize) < t.actions.len()),
                Rush | Run | Strafe | Knight => assert!(matches!(t.code[x as usize].0, Play)),
                _ => (),
            }
        }
    }
}
#[test]
fn scenario_matrix() {
    for k in 0..3 {
        let mut seen = std::collections::BTreeSet::new();
        let mut seed = 734535u32;
        let mut rng = |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed as u64 * n as u64) >> 32) as i32
        };
        let mut s = State::default();
        for step in 0..200000 {
            let mut p = observe(rng(2400) as f32, (rng(360) - 180) as f32);
            p.angry = rng(2) > 0;
            p.parts = [rng(3), rng(3)];
            p.difficulty = 1 + rng(3);
            s.routes = [true, true];
            if step % 503 == 0 && k < 2 {
                s.broken = true;
            }
            let slot = s.next(k, p, seed_for(k));
            assert_eq!(s.overflow, 0, "{k} {step} {} {}", p.cm, p.angle);
            if !matches!(slot, TURN_LEFT | TURN_RIGHT | UNDER | 135 | 136) {
                seen.insert((slot, action(k, slot).unwrap().0));
            }
            s.tick(90., p.angry);
            s.stopped(k, p, false);
        }
        let missing: Vec<_> = TREES[k]
            .actions
            .iter()
            .enumerate()
            .filter(|(j, (c, _))| !seen.contains(&(BASE + *j as u8, *c)))
            .collect();
        println!("variant {k} observed {} missing {missing:?}", seen.len());
        assert!(missing.is_empty());
    }
}
fn seed_for(k: usize) -> u32 {
    32145 + k as u32
}

#[test]
fn source_periods_and_cooldown() {
    let p = observe(310., 0.);
    let mut s = State {
        attack: 3,
        ..Default::default()
    };
    s.next(0, p, 781);
    assert!((7..=10).contains(&s.num));
    assert_eq!(s.attack, 0);
    let mut s = State {
        dig: 16,
        ..Default::default()
    };
    assert_eq!(action(0, s.next(0, p, 781)).unwrap().0, 40);
    assert_eq!(s.dig, 0);
    let mut s = State {
        attack: 13,
        ..Default::default()
    };
    assert_eq!(action(1, s.next(1, p, 781)).unwrap().0, 54);
    for time in [599., 600.] {
        let mut s = play_from(2, |op| matches!(op, Ready));
        s.available = false;
        s.awe = 1;
        s.cool = 0.;
        s.tick(time, true);
        let slot = s.next(2, Sense { angry: true, ..p }, 1);
        assert_eq!(s.available, time >= 600.);
        assert_eq!(action(2, slot).unwrap().0, 98);
    }
    for (k, limit) in [(0, 200.), (1, 400.)] {
        let mut s = play_from(k, |op| matches!(op, Rush));
        let q = observe(limit, 0.);
        s.next(k, q, 1);
        assert!(s.moving());
        assert_eq!(s.speed, 30.);
        assert!(s.stopped(k, observe(limit - 1., 0.), false));
    }
}
#[test]
fn broken_claw_dispatch() {
    let t = &TREES[2];
    let mut count = 0;
    for (i, &Inst(op, x, _, yes, _)) in t.code.iter().enumerate() {
        if !matches!(op, Part)
            || x != 0
            || !matches!(t.code[t.code[yes as usize].3 as usize].0, Part)
        {
            continue;
        }
        count += 1;
        for (parts, c) in [
            ([0, 0], 120),
            ([1, 1], 120),
            ([2, 0], 122),
            ([0, 2], 123),
            ([2, 2], 102),
        ] {
            let mut s = State {
                active: true,
                pc: i as u16,
                ..Default::default()
            };
            let p = Sense {
                parts,
                difficulty: 1,
                ..observe(310., 0.)
            };
            assert_eq!(action(2, s.next(2, p, 29)).unwrap().0, c);
        }
    }
    assert!(count > 0)
}

#[test]
fn swordmaster_rechecks_each_cut_before_period_reset() {
    // Locate the actual continuation after ClawEnhance instead of pinning PC numbers.
    let t = &TREES[1];
    let mut outcomes = [0; 4];
    for seed in 1..=50000 {
        let mut s = State {
            attack: 13,
            ..Default::default()
        };
        let p = observe(310., 0.);
        let slot = s.next(1, p, seed);
        if action(1, slot).map(|v| v.0) != Some(54) {
            continue;
        }
        let Inst(Rand, x, 2, _, _) = t.code[s.pc as usize] else {
            panic!()
        };
        // SwordMaster's second child is the AOE sequence. Its three independent
        // Random nodes may take AlwaysTrue, returning success without an animation.
        let mut pc = t.choices[x as usize + 1].1;
        let mut cuts = 0;
        for _ in 0..3 {
            let Inst(Face, 0, _, select, _) = t.code[pc as usize] else {
                panic!()
            };
            let Inst(Rand, j, 2, _, _) = t.code[select as usize] else {
                panic!()
            };
            let pair = &t.choices[j as usize..j as usize + 2];
            assert_eq!((pair[0].0, pair[1].0), (20, 80));
            let Inst(Play, idx, _, after, _) = t.code[pair[0].1 as usize] else {
                panic!()
            };
            assert_eq!(t.actions[idx as usize], (56, true));
            assert_eq!(pair[1].1, after);
            if s.pick(pair) == pair[0].1 {
                cuts += 1;
            }
            pc = after;
        }
        assert!(matches!(
            t.code[pc as usize],
            Inst(SetAttackPeriod, 0, _, 0, _)
        ));
        outcomes[cuts] += 1;
    }
    assert!(outcomes.iter().all(|&x| x > 0));
    println!("SwordMaster AOE 0/1/2/3 successful cuts {outcomes:?}");
}

#[test]
fn one_strafe_before_swing() {
    for k in 0..3 {
        let tree = &TREES[k];
        let mut directions = [false; 2];
        for (pc, &Inst(op, x, _, _, _)) in tree.code.iter().enumerate() {
            if !matches!(op, Strafe) {
                continue;
            }
            let clip = tree.actions[tree.code[x as usize].1 as usize].0;
            let left = matches!(clip, 61 | 78);
            directions[left as usize] = true;
            let mut state = State {
                active: true,
                pc: pc as u16,
                ..Default::default()
            };
            let p = observe(1300., if left { 90. } else { -90. });
            let slot = state.next(k, p, 1);
            assert_eq!(action(k, slot).unwrap().0, clip);
            assert_eq!(state.offset as f32, p.angle);
            assert_ne!(state.next(k, p, 1), slot);
            let mut state = State {
                active: true,
                pc: pc as u16,
                ..Default::default()
            };
            assert_ne!(state.next(k, observe(230., p.angle), 1), slot);
        }
        assert_eq!(directions, [true, true]);
    }
}

#[test]
fn proactive_ceiling_does_not_erase_combo_counter() {
    for k in 0..2 {
        let mut s = State {
            since_roof: 4,
            routes: [true, false],
            attack: 2,
            ..Default::default()
        };
        let p = observe(390., 0.);
        assert_eq!(s.next(k, p, 900), 135);
        assert!(s.bonus_roof);
        let mut path = Vec::new();
        for _ in 0..28 {
            let slot = s.next(k, p, 900);
            if !s.bonus_roof {
                break;
            }
            if let Some((clip, _)) = action(k, slot) {
                path.push(clip);
            }
            s.tick(301., false);
            s.stopped(k, p, false);
        }
        assert_eq!(&path[..3], &[64, 27, 65]);
        assert_eq!(path.last(), Some(&28));
        assert!(!s.bonus_roof && s.attack == 2);
    }
    let s = State::default();
    assert_eq!(s.rate(1, false), 1.12);
    assert_eq!(s.rate(1, true), 1.42);
}
