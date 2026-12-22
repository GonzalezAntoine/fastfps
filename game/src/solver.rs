//! Bot chercheur : il explore les actions possibles (direction, saut, dash, flash, accroupi)
//! avec la vraie physique et les vraies règles du jeu, et garde les meilleures pistes.
//! S'il atteint le checkpoint suivant, la section est faisable. Il ne prouve pas l'inverse.

use super::*;
use crate::traps::TrapState;
use crate::{CHALLENGE_RANGE, DASH_CHARGES, DASH_RECHARGE, DASH_SPEED, DASH_TIME, FLASH_COOLDOWN_CHALLENGE, FLASH_DISTANCE};

const DT: f32 = 1.0 / 60.0;
/// Une décision tous les 6 pas (0,1 s) : le rythme d'un bon joueur, pas d'une machine.
const TICKS: usize = 6;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button {
    None,
    Jump,
    Dash,
    Flash,
    Crouch,
}

#[derive(Clone)]
struct Node {
    player: CharacterController,
    traps: TrapState,
    dash: f32,
    flash: f32,
    way: usize,
    score: f32,
    parent: usize,
}

/// Ce que le bot a le droit d'utiliser.
#[derive(Clone, Copy)]
pub struct Skills {
    pub walls: bool,
    pub dash: bool,
    pub flash: bool,
    pub slide: bool,
    pub souls: bool,
    pub pads: bool,
    /// Plateformes mobiles et dalles fragiles.
    pub machines: bool,
}

pub const ALL_SKILLS: Skills = Skills { walls: true, dash: true, flash: true, slide: true, souls: true, pads: true, machines: true };

pub struct Solution {
    pub time: f32,
    /// Position des yeux, tous les dixièmes de seconde.
    pub eyes: Vec<Vec3>,
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Distance restante le long des points de passage, avec un bonus pour ce qu'il reste en réserve.
fn score(n: &Node, ways: &[Vec3]) -> f32 {
    let p = n.player.position;
    let next = ways[n.way];
    let mut left = p.distance(next);
    for pair in ways[n.way..].windows(2) {
        // Les montées à venir comptent déjà : passer un point ne doit jamais sembler être un recul.
        left += pair[0].distance(pair[1]) + (pair[1].y - pair[0].y).max(0.0) * 1.3;
    }
    let below = (next.y - p.y).max(0.0);
    let toward = flat(next - p).normalize_or_zero().dot(n.player.velocity);
    left + below * 1.3 - n.dash * 0.9 - n.player.air_jumps_left() as f32 * 0.9
        - if n.flash <= 0.0 { 0.8 } else { 0.0 }
        - toward.clamp(-10.0, 16.0) * 0.12
}

/// Cherche un chemin de `start` au bout de `ways`, à partir de l'instant `clock`.
pub fn solve(
    level: &mut Level,
    world: &mut CollisionWorld,
    start: Vec3,
    ways: &[Vec3],
    clock: f32,
    skills: Skills,
    (beam, seconds): (usize, f32),
) -> Result<Solution, String> {
    if !skills.souls {
        level.traps.souls.clear();
    }
    if !skills.pads {
        level.pads.clear();
    }
    if !skills.machines {
        for m in level.traps.movers.drain(..) {
            world.remove(m.collider);
        }
        for c in level.traps.crumbles.drain(..) {
            world.remove(c.collider);
        }
    }
    let level = &*level;
    let mut player = CharacterController::new(start);
    player.settings.sprint_speed = crate::SPRINT_SPEED;
    player.settings.wall_run_enabled = skills.walls;
    player.settings.wall_jump_enabled = skills.walls;
    player.settings.slide_enabled = skills.slide;
    let mut traps = TrapState::new(&level.traps);
    traps.clock = clock;
    let first = Node {
        player,
        traps,
        dash: if skills.dash { DASH_CHARGES } else { 0.0 },
        flash: if skills.flash { 0.0 } else { f32::INFINITY },
        way: 0,
        score: 0.0,
        parent: 0,
    };
    let mut layers: Vec<Vec<Node>> = vec![vec![first]];
    let mut best = (f32::INFINITY, Vec3::ZERO);

    for depth in 1..=(seconds * 60.0) as usize / TICKS {
        let mut children: Vec<(Node, Vec3, Button)> = Vec::new();
        for (index, n) in layers[depth - 1].iter().enumerate() {
            let ahead = flat(ways[n.way] - n.player.position).normalize_or(Vec3::NEG_Z);
            for angle in [0.0f32, 25.0, -25.0, 60.0, -60.0, 100.0, -100.0, 180.0] {
                let dir = Quat::from_rotation_y(angle.to_radians()) * ahead;
                for button in [Button::None, Button::Jump, Button::Dash, Button::Flash, Button::Crouch] {
                    let useful = match button {
                        Button::None => true,
                        Button::Jump => true,
                        Button::Dash => n.dash >= 1.0 && angle.abs() <= 100.0,
                        Button::Flash => n.flash <= 0.0 && angle.abs() <= 60.0,
                        Button::Crouch => skills.slide && angle.abs() <= 25.0,
                    };
                    if useful {
                        children.push((Node { parent: index, ..n.clone() }, dir, button));
                    }
                }
            }
            // Attendre sur place (plateformes, lames)
            if n.player.is_grounded() {
                children.push((Node { parent: index, ..n.clone() }, Vec3::ZERO, Button::None));
            }
        }
        for tick in 0..TICKS {
            let now = clock + ((depth - 1) * TICKS + tick + 1) as f32 * DT;
            level.traps.place_movers(world, now);
            children.retain_mut(|(n, dir, button)| {
                if tick == 0 {
                    match button {
                        Button::Dash => {
                            n.player.dash(*dir + Vec3::Y * 0.08, DASH_SPEED, DASH_TIME);
                            n.dash -= 1.0;
                        }
                        Button::Flash => {
                            // Le flash teste les collisions : les dalles doivent être dans le bon état.
                            if n.player.blink(world, *dir, FLASH_DISTANCE).is_none() {
                                return false;
                            }
                            n.flash = FLASH_COOLDOWN_CHALLENGE;
                        }
                        _ => {}
                    }
                }
                let input = MoveInput {
                    wish_dir: *dir,
                    sprint: true,
                    jump: *button == Button::Jump && tick == 0,
                    crouch: *button == Button::Crouch,
                };
                let (_, events) = n.traps.step(level, world, &mut n.player, input, DT);
                if skills.dash {
                    n.dash = (n.dash + DT / DASH_RECHARGE).min(DASH_CHARGES);
                }
                n.flash = (n.flash - DT).max(0.0);
                if events.soul.is_some() {
                    n.dash = if skills.dash { DASH_CHARGES } else { 0.0 };
                    n.flash = if skills.flash { 0.0 } else { f32::INFINITY };
                }
                !events.killed
            });
        }
        let mut next: Vec<Node> = Vec::with_capacity(children.len());
        for (mut n, _, _) in children {
            while n.way + 1 < ways.len() {
                let d = n.player.position - ways[n.way];
                if flat(d).length() < 2.6 && d.y.abs() < 2.8 {
                    n.way += 1;
                } else {
                    break;
                }
            }
            n.score = score(&n, ways);
            next.push(n);
        }
        // Arrivé : même règle que les checkpoints du jeu, mais posé sur ses pieds
        let last = ways[ways.len() - 1];
        let arrived = next.iter().find(|n| {
            let d = n.player.position - last;
            n.way + 1 == ways.len() && n.player.is_grounded() && flat(d).length() < 3.0 && d.y.abs() < 1.0
        });
        if let Some(n) = arrived {
            let mut eyes = vec![n.player.eye_position()];
            let mut at = n.parent;
            for layer in layers.iter().rev() {
                eyes.push(layer[at].player.eye_position());
                at = layer[at].parent;
            }
            eyes.reverse();
            return Ok(Solution { time: (depth * TICKS) as f32 * DT, eyes });
        }
        next.sort_by(|a, b| a.score.total_cmp(&b.score));
        // Diversité : pas plus de trois pistes presque identiques
        let mut seen: std::collections::HashMap<[i32; 6], u32> = std::collections::HashMap::new();
        next.retain(|n| {
            let (p, v) = (n.player.position, n.player.velocity);
            let cell = [
                (p.x / 0.6).round() as i32,
                (p.y / 0.6).round() as i32,
                (p.z / 0.6).round() as i32,
                (v.x / 4.0).round() as i32,
                (v.y / 3.0).round() as i32,
                (v.z / 4.0).round() as i32,
            ];
            let count = seen.entry(cell).or_default();
            *count += 1;
            *count <= 2
        });
        // Quelques pistes attendent sur place : la plateforme ou la lame suivante va arriver.
        let waiting: Vec<Node> = next
            .iter()
            .skip(beam)
            .filter(|n| n.player.is_grounded() && n.player.horizontal_speed() < 1.0)
            .take(6)
            .cloned()
            .collect();
        next.truncate(beam);
        next.extend(waiting);
        let Some(top) = next.first() else {
            return Err(format!("plus aucune piste à {:.1} s ; au plus près : {:.1} m du but, en {}", depth as f32 * 0.1, best.0, best.1));
        };
        if top.score < best.0 {
            best = (top.score, top.player.position);
        }
        layers.push(next);
    }
    Err(format!("temps écoulé ; au plus près : {:.1} m du but, en {}", best.0, best.1))
}

/// Mécaniques retirées au bot, section par section : sans elles, il ne doit pas passer.
const WITHOUT: [&[fn(&mut Skills)]; 6] = [
    &[],
    &[no_walls, no_walls, no_walls, no_walls, no_walls],
    &[no_souls, no_souls, no_souls, no_flash, no_souls],
    &[no_machines, no_machines, no_machines, no_machines, no_machines],
    &[no_slide, no_slide, no_pads, no_slide, no_slide],
    &[no_walls, only_jumps, no_souls, no_flash, no_pads],
];

fn no_walls(s: &mut Skills) {
    s.walls = false;
}
/// Le tour du donjon a des corniches : seuls dash et flash peuvent remplacer les murs.
fn only_jumps(s: &mut Skills) {
    s.walls = false;
    s.dash = false;
    s.flash = false;
}
fn no_souls(s: &mut Skills) {
    s.souls = false;
}
fn no_flash(s: &mut Skills) {
    s.flash = false;
}
fn no_machines(s: &mut Skills) {
    s.machines = false;
}
/// Le flash peut remplacer l'élan : on retire les deux.
fn no_slide(s: &mut Skills) {
    s.slide = false;
    s.flash = false;
}
fn no_pads(s: &mut Skills) {
    s.pads = false;
    s.flash = false;
}

/// Joue une station section par section, avec deux rythmes de départ différents ; vérifie que
/// chaque cible est visible depuis le chemin suivi, et que la mécanique au programme de chaque
/// section est indispensable.
fn prove(index: usize) {
    let station = &STATIONS[index];
    let mut world = CollisionWorld::new();
    let level = station.build(None, &mut world);
    let sections = level.route.iter().filter(|s| !s.is_empty()).count();
    assert_eq!(sections + 1, level.checkpoints.len(), "{}", station.name);
    // Chaque checkpoint demande la cible de sa section
    assert_eq!(level.gates, (0..=sections).collect::<Vec<_>>(), "{}", station.name);

    let run = |i: usize, clock: f32, skills: Skills, effort: (usize, f32)| {
        let mut world = CollisionWorld::new();
        let mut level = STATIONS[index].build(None, &mut world);
        let start = level.checkpoints[i].0;
        let ways = level.route[i].clone();
        solve(&mut level, &mut world, start, &ways, clock, skills, effort)
    };
    // Sections indépendantes : chacune sur son fil, avec son propre monde.
    let run = &run;
    let results: Vec<[Result<Solution, String>; 3]> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..sections)
            .map(|i| {
                scope.spawn(move || {
                    let mut fewer = ALL_SKILLS;
                    WITHOUT[index][i](&mut fewer);
                    [
                        run(i, 0.0, ALL_SKILLS, (90, 16.0)),
                        run(i, 37.3, ALL_SKILLS, (90, 16.0)),
                        run(i, 0.0, fewer, (90, 9.0)),
                    ]
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    let mut total = 0.0;
    let mut eyes = Vec::new();
    let mut failed = Vec::new();
    for (i, [a, b, fewer]) in results.into_iter().enumerate() {
        for r in [a, b] {
            match r {
                Ok(s) => {
                    println!("{} - section {} : {:.1} s", station.name, i + 1, s.time);
                    total += s.time * 0.5;
                    eyes.extend(s.eyes);
                }
                Err(e) => failed.push(format!("section {} (départ {}) : {e}", i + 1, level.checkpoints[i].0)),
            }
        }
        if let Ok(s) = fewer {
            let path: Vec<String> = s.eyes.iter().step_by(3).map(|e| format!("{:.0},{:.0},{:.0}", e.x, e.y, e.z)).collect();
            failed.push(format!("section {} : passe sans la mécanique prévue, en {:.1} s : {}", i + 1, s.time, path.join(" ")));
        }
    }
    for (i, &t) in level.target_spots.iter().enumerate() {
        let seen = eyes.iter().any(|&e| {
            let d = t - e;
            d.length() < CHALLENGE_RANGE - 2.0
                && world.raycast(&Ray::new(e, d.normalize()), d.length() - 0.7).is_none()
        });
        if !seen {
            failed.push(format!("cible {} jamais visible à portée de tir", i + 1));
        }
    }
    println!("{} : {total:.1} s au total", station.name);
    assert!(failed.is_empty(), "{} :\n{}", station.name, failed.join("\n"));
    // Les médailles restent à portée : la plus dure laisse de la marge sur le bot.
    let [bronze, silver, gold, eclipse] = station.medals;
    assert!(bronze > silver && silver > gold && gold > eclipse && eclipse > total * 1.3, "{total}");
}

#[test]
fn la_gorge_est_faisable() {
    prove(1);
}

#[test]
fn les_ames_est_faisable() {
    prove(2);
}

#[test]
fn l_horloge_est_faisable() {
    prove(3);
}

#[test]
fn l_abime_est_faisable() {
    prove(4);
}

#[test]
fn l_ascension_est_faisable() {
    prove(5);
}
