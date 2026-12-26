// Generated from em013 sequence HitCol and weapon firemode, GU 60 Hz.
fn contacts(clip:u16)->&'static [(f32,f32,u16,u8,u8)] {match clip {
2 => &[ // Run
(0.0,42.0,4,13,13), // BodyAttackByDragonDash,HeadAttackByDragonDash
],
4 => &[ // Dash
(0.6,49.5,4,13,13), // BodyAttackByDragonDash,HeadAttackByDragonDash
(49.5,52.5,4,14,13), // BodyAttackByDragonDash,HeadAttackByDragonDash,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(52.5,56.0,4,15,16), // BodyAttackByDragonDash,HeadAttackByDragonDash,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
12 => &[ // FormalBite
(73.5,81.72,0,17,17), // BodyAttackByDragonDashRun,HeadAttackByDragonDash
],
13 => &[ // RightHandAttack
(34.5,49.5,1,18,18), // RightHandAttack
(49.5,52.5,1,19,18), // RightHandAttack,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(52.5,63.0,1,20,21), // RightHandAttack,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(63.0,90.0,1,22,23), // WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
14 => &[ // LeftHandAttack
(34.5,49.5,2,24,24), // LeftHandAttack
(49.5,52.5,2,25,24), // LeftHandAttack,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(52.5,63.0,2,26,27), // LeftHandAttack,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(63.0,90.0,2,22,23), // WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
16 => &[ // BackTail
(10.6,91.6,3,22,23), // WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
17 => &[ // SideFling_Left
(75.0,79.8,5,28,28), // WholeBodyAtt
(79.8,117.0,5,29,30), // WholeBodyAtt,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(117.0,124.5,5,22,23), // WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
18 => &[ // SideFling_Right
(75.0,79.8,5,28,28), // WholeBodyAtt
(79.8,114.0,5,29,30), // WholeBodyAtt,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(114.0,124.5,5,22,23), // WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
19 => &[ // SidewayCircularAttack_Right
(111.0,168.0,6,29,30), // WholeBodyAtt,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(168.0,187.5,6,22,23), // WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
20 => &[ // RushDrift
(0.6,13.5,4,28,28), // WholeBodyAtt
(13.5,40.32,4,29,30), // WholeBodyAtt,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(40.32,52.5,4,31,28), // WholeBodyAtt,WholeBodyTail03
(52.5,54.0,4,32,255), // WholeBodyTail03
],
21 => &[ // RushThumpF
(49.5,52.5,11,33,255), // WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(52.5,54.0,11,22,23), // WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(54.0,90.0,11,34,35), // WholeBodyAtt,WholeBodyHead,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
(90.0,106.5,11,36,36), // WholeBodyAtt,WholeBodyHead
],
22 => &[ // JumpPressure_Normal
(79.8,202.5,3,29,30), // WholeBodyAtt,WholeBodyTail00,WholeBodyTail02,WholeBodyTail03,WholeBodyTail04
],
47 => &[ // BackBite
(84.0,87.0,10,37,37), // RightHandAttack,WholeBodyAtt,WholeBodyHead
(87.0,96.0,10,38,38), // LeftHandAttack,RightHandAttack,WholeBodyAtt,WholeBodyHead
(96.0,100.5,10,39,39), // LeftHandAttack,WholeBodyAtt,WholeBodyHead
(100.5,118.5,10,36,36), // WholeBodyAtt,WholeBodyHead
(118.5,129.0,10,37,37), // RightHandAttack,WholeBodyAtt,WholeBodyHead
(129.0,130.5,10,39,39), // LeftHandAttack,WholeBodyAtt,WholeBodyHead
(130.5,136.5,10,40,40), // LeftHandAttack,WholeBodyHead
(136.5,138.0,10,24,24), // LeftHandAttack
],
_=>&[]}}
