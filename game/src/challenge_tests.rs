//! Des « bots » jouent chaque section du Calvaire avec la vraie physique du jeu,
//! sur la géométrie exacte du niveau (construit sans GPU). Si un test échoue,
//! un saut est devenu trop long ou un passage est bouché.

use super::*;

const DT: f32 = 1.0 / 60.0;

fn course() -> CollisionWorld {
    let mut w = CollisionWorld::new();
    build(None, &mut w);
    w
}

fn player(at: Vec3) -> CharacterController {
    let mut p = CharacterController::new(at);
    p.settings.sprint_speed = 10.5; // comme dans le jeu
    p
}

/// Laisse le joueur se poser.
fn settle(w: &CollisionWorld, p: &mut CharacterController) {
    for _ in 0..20 {
        p.update(w, MoveInput::default(), DT);
    }
}

/// Y a-t-il du sol `dist` mètres devant ?
fn ground_ahead(w: &CollisionWorld, p: &CharacterController, dir: Vec3, dist: f32) -> bool {
    let from = p.position + dir * dist + Vec3::Y * 0.5;
    w.raycast(&Ray::new(from, Vec3::NEG_Y), 1.2).is_some()
}

/// Mur juste devant (à hauteur de poitrine) ?
fn wall_ahead(w: &CollisionWorld, p: &CharacterController, dir: Vec3) -> bool {
    w.raycast(&Ray::new(p.position + Vec3::Y * 1.0, dir), 0.9).is_some()
}

/// Simule jusqu'à `done` (renvoie le temps) ou un échec (chute, temps écoulé).
fn sim(
    w: &CollisionWorld,
    p: &mut CharacterController,
    seconds: f32,
    mut policy: impl FnMut(&mut CharacterController) -> MoveInput,
    done: impl Fn(&CharacterController) -> bool,
) -> Option<f32> {
    let mut t = 0.0;
    while t < seconds {
        let input = policy(p);
        p.update(w, input, DT);
        t += DT;
        if done(p) {
            return Some(t);
        }
        if p.position.y < -22.0 {
            return None;
        }
    }
    None
}

/// Le joueur va-t-il tomber dans le vide (rien sous lui sur 3 m) ?
fn over_void(w: &CollisionWorld, p: &CharacterController) -> bool {
    w.raycast(&Ray::new(p.position + Vec3::Y * 0.1, Vec3::NEG_Y), 3.0).is_none()
}

/// Bot coureur : sprinte vers `dir`, saute au bord, et ne fait son double saut que
/// s'il retombe au-dessus du vide (comme un joueur qui « rattrape » un saut trop court).
fn runner(w: &CollisionWorld, dir: Vec3) -> impl FnMut(&mut CharacterController) -> MoveInput + '_ {
    let mut takeoff = 0.0;
    move |p| {
        let edge = p.is_grounded() && !ground_ahead(w, p, dir, 0.9);
        if edge {
            takeoff = p.position.y;
        }
        let rescue = !p.is_grounded()
            && p.velocity.y < 0.0
            && p.position.y < takeoff + 0.3
            && p.air_jumps_left() > 0
            && over_void(w, p);
        MoveInput { wish_dir: dir, sprint: true, jump: edge || rescue, crouch: false }
    }
}

/// Bot grimpeur : avance, saute quand un mur le bloque (l'escalade est automatique).
fn climber(w: &CollisionWorld, dir: Vec3) -> impl FnMut(&mut CharacterController) -> MoveInput + '_ {
    move |p| {
        let jump = p.is_grounded() && wall_ahead(w, p, dir);
        MoveInput { wish_dir: dir, sprint: false, jump, crouch: false }
    }
}

/// Direction horizontale vers `target` (0 si on est dessus).
fn toward(p: &CharacterController, target: Vec3) -> Vec3 {
    let d = Vec3::new(target.x - p.position.x, 0.0, target.z - p.position.z);
    if d.length() < 0.5 { Vec3::ZERO } else { d.normalize() }
}

/// Bot « saut + dash + double saut » : court vers `dir`, saute au bord, puis en l'air vise
/// `target` ; dash et double saut seulement s'il va tomber dans le vide.
fn dasher(w: &CollisionWorld, dir: Vec3, target: Vec3) -> impl FnMut(&mut CharacterController) -> MoveInput + '_ {
    let mut dashed = false;
    let mut takeoff = 0.0;
    move |p| {
        let edge = p.is_grounded() && !ground_ahead(w, p, dir, 0.9);
        if edge {
            takeoff = p.position.y;
        }
        let airborne = !p.is_grounded();
        let falling_short = airborne && p.velocity.y < 1.0 && over_void(w, p) && toward(p, target) != Vec3::ZERO;
        if falling_short && !dashed {
            p.dash(toward(p, target) + Vec3::Y * 0.08, 24.0, 0.16);
            dashed = true;
        }
        let rescue = falling_short && !p.is_dashing() && p.position.y < takeoff + 0.3 && p.air_jumps_left() > 0;
        let wish = if airborne { toward(p, target) } else { dir };
        MoveInput { wish_dir: wish, sprint: true, jump: edge || rescue, crouch: false }
    }
}

#[test]
fn huit_cibles_et_des_checkpoints() {
    let mut w = CollisionWorld::new();
    let level = build(None, &mut w);
    assert_eq!(level.target_spots.len(), 8);
    assert!(level.checkpoints.len() >= 6);
}

#[test]
fn la_tour_de_depart_s_escalade() {
    let w = course();
    let mut p = player(vec3(-5.0, 0.05, 7.5));
    settle(&w, &mut p);
    let t = sim(&w, &mut p, 8.0, climber(&w, Vec3::NEG_Z), |p| p.is_grounded() && p.position.y > 6.5);
    assert!(t.is_some(), "bloqué en {}", p.position);
}

#[test]
fn les_breches_se_franchissent() {
    let w = course();
    let mut p = player(vec3(0.0, 0.05, -4.0));
    settle(&w, &mut p);
    let t = sim(&w, &mut p, 8.0, runner(&w, Vec3::NEG_Z), |p| {
        p.is_grounded() && p.position.z < -43.5 && p.position.y > -0.5
    });
    assert!(t.is_some(), "tombé ou bloqué en {}", p.position);
}

#[test]
fn la_plateforme_de_la_cible_2_s_atteint_au_dash() {
    let w = course();
    let mut p = player(vec3(-1.5, 0.05, -23.5));
    settle(&w, &mut p);
    let t = sim(&w, &mut p, 4.0, dasher(&w, Vec3::X, vec3(11.8, 0.5, -23.5)), |p| {
        p.is_grounded() && p.position.x > 8.3 && p.position.y > 0.3
    });
    assert!(t.is_some(), "raté : {}", p.position);
}

#[test]
fn le_couloir_se_traverse_en_wall_run() {
    let w = course();
    let mut p = player(vec3(0.0, 0.05, -44.0));
    settle(&w, &mut p);
    let mut side = 1.0;
    let mut run_time = 0.0;
    let mut wall_jumps = 0;
    let t = sim(
        &w,
        &mut p,
        8.0,
        |p| {
            // Au bout des murs, on vise le centre du palier.
            let dir = if p.position.z < -67.0 {
                toward(p, vec3(0.0, -1.5, -77.0))
            } else {
                (Vec3::NEG_Z + Vec3::X * side * 0.35).normalize()
            };
            let edge = p.is_grounded() && !ground_ahead(&w, p, Vec3::NEG_Z, 0.9);
            let mut jump = edge;
            if p.is_wall_running() {
                run_time += DT;
                if run_time > 1.0 {
                    jump = true;
                    side = -side;
                    run_time = 0.0;
                    wall_jumps += 1;
                }
            }
            MoveInput { wish_dir: dir, sprint: true, jump, crouch: false }
        },
        |p| p.is_grounded() && p.position.z < -71.5 && p.position.y > -2.0,
    );
    assert!(t.is_some(), "tombé dans le couloir : {}", p.position);
    assert!(wall_jumps > 0, "le bot aurait dû courir sur un mur");
}

#[test]
fn le_couloir_ne_se_saute_pas_sans_les_murs() {
    // Sans wall run (le bot ne vise pas les murs), le saut est trop long.
    let w = course();
    let mut p = player(vec3(0.0, 0.05, -44.0));
    settle(&w, &mut p);
    let t = sim(&w, &mut p, 6.0, runner(&w, Vec3::NEG_Z), |p| p.is_grounded() && p.position.z < -71.5);
    assert!(t.is_none(), "le couloir est trop facile : atteint sans wall run");
}

#[test]
fn la_cheminee_se_grimpe_en_wall_jumps() {
    let w = course();
    let mut p = player(vec3(0.0, -1.45, -81.5));
    settle(&w, &mut p);
    let mut side = 1.0f32;
    let t = sim(
        &w,
        &mut p,
        25.0,
        |p| {
            if p.position.y > 7.6 {
                // Au-dessus des murs : on passe sur le belvédère
                return MoveInput { wish_dir: Vec3::NEG_Z, ..Default::default() };
            }
            let mut jump = p.is_grounded();
            if p.position.x * side > 1.1 {
                jump = true; // contre le mur visé : rebond vers l'autre
                side = -side;
            }
            MoveInput { wish_dir: Vec3::X * side, sprint: false, jump, crouch: false }
        },
        |p| p.is_grounded() && p.position.z < -84.6 && p.position.y > 7.0,
    );
    assert!(t.is_some(), "bloqué dans la cheminée : {}", p.position);
}

#[test]
fn on_entre_dans_la_crypte_au_flash() {
    let w = course();
    let mut p = player(vec3(0.0, 2.05, -101.5));
    settle(&w, &mut p);
    let to = p.blink(&w, Vec3::NEG_Z, 7.5).expect("flash refusé");
    assert!(to.z < -106.3 && to.z > -111.7, "arrivée hors de la crypte : {to}");

    // Sans flash, la façade bloque.
    let mut q = player(vec3(0.0, 2.05, -101.5));
    settle(&w, &mut q);
    sim(&w, &mut q, 3.0, |_| MoveInput { wish_dir: Vec3::NEG_Z, ..Default::default() }, |_| false);
    assert!(q.position.z > -105.6, "on traverse la façade sans flash : {}", q.position);
}

#[test]
fn le_tunnel_exige_de_s_accroupir() {
    let w = course();
    // Debout : bloqué à l'entrée
    let mut p = player(vec3(0.0, -3.95, -116.0));
    settle(&w, &mut p);
    sim(&w, &mut p, 6.0, |_| MoveInput { wish_dir: Vec3::NEG_Z, sprint: true, ..Default::default() }, |_| false);
    assert!(p.position.z > -143.0, "on passe debout sous le tunnel : {}", p.position);

    // En glissade : on passe
    let mut p = player(vec3(0.0, -3.95, -116.0));
    settle(&w, &mut p);
    let mut crouch = false;
    let t = sim(
        &w,
        &mut p,
        12.0,
        |p| {
            crouch |= p.horizontal_speed() > 8.0;
            MoveInput { wish_dir: Vec3::NEG_Z, sprint: true, jump: false, crouch }
        },
        |p| p.position.z < -161.0,
    );
    assert!(t.is_some(), "bloqué dans le tunnel : {}", p.position);
}

#[test]
fn la_piste_mene_a_la_plateforme_suivante() {
    let w = course();
    let mut p = player(vec3(0.0, -8.95, -160.5));
    settle(&w, &mut p);
    let t = sim(&w, &mut p, 4.0, runner(&w, Vec3::NEG_Z), |p| {
        p.is_grounded() && p.position.z < -176.5 && p.position.y > -9.5
    });
    assert!(t.is_some(), "raté : {}", p.position);
}

#[test]
fn le_tremplin_mene_a_la_fleche() {
    let w = course();
    let mut p = player(vec3(0.0, -8.75, -182.0));
    settle(&w, &mut p);
    p.launch(vec3(0.0, 23.0, -8.0)); // comme le tremplin du jeu
    let t = sim(
        &w,
        &mut p,
        4.0,
        |_| MoveInput { wish_dir: Vec3::NEG_Z, ..Default::default() },
        |p| p.is_grounded() && p.position.y > 1.5 && p.position.z < -190.0,
    );
    assert!(t.is_some(), "raté : {}", p.position);
}

#[test]
fn la_fleche_s_escalade() {
    let w = course();
    let mut p = player(vec3(0.0, 2.05, -194.0));
    settle(&w, &mut p);
    let t = sim(&w, &mut p, 10.0, climber(&w, Vec3::NEG_Z), |p| {
        p.is_grounded() && p.position.y > 10.5 && p.position.z < -207.3
    });
    assert!(t.is_some(), "bloqué en {}", p.position);
}

#[test]
fn le_pilier_isole_s_atteint() {
    let w = course();
    let mut p = player(vec3(-2.5, 10.85, -208.0));
    settle(&w, &mut p);
    let t = sim(&w, &mut p, 4.0, dasher(&w, Vec3::X, vec3(15.0, 10.8, -208.0)), |p| {
        p.is_grounded() && p.position.x > 11.3 && p.position.y > 10.0
    });
    assert!(t.is_some(), "raté : {}", p.position);
}

