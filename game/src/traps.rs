//! Mécanismes des parcours : plateformes mobiles, dalles qui s'effondrent, âmes qui rechargent
//! les capacités en plein vol, lames circulaires.
//!
//! Tout dépend d'une horloge avancée à pas fixe : un parcours se rejoue à l'identique, et les
//! bots de test (`solver.rs`) utilisent exactement les mêmes règles que le jeu.

use std::f32::consts::TAU;

use fastfps_engine::prelude::*;

use crate::level::Level;

const TAG_MOVER: u64 = 1 << 33;
const TAG_CRUMBLE: u64 = 1 << 34;

/// Une dalle tient ce temps après le premier contact…
pub const CRUMBLE_DELAY: f32 = 0.55;
/// … et revient après celui-ci.
pub const CRUMBLE_RETURN: f32 = 2.6;
/// Une âme ramassée réapparaît après ce délai.
pub const SOUL_RETURN: f32 = 3.0;
const SOUL_RADIUS: f32 = 1.35;

/// Va-et-vient régulier entre `a` et `b` (ralentit aux extrémités).
#[derive(Clone, Copy, Debug)]
pub struct Shuttle {
    pub a: Vec3,
    pub b: Vec3,
    pub period: f32,
    /// Décalage, en fraction de période.
    pub phase: f32,
}

impl Shuttle {
    pub fn at(&self, clock: f32) -> Vec3 {
        let k = 0.5 - 0.5 * (TAU * (clock / self.period + self.phase)).cos();
        self.a.lerp(self.b, k)
    }
}

/// Plateforme mobile : elle transporte le joueur, et un saut garde son élan.
#[derive(Clone, Copy, Debug)]
pub struct Mover {
    pub path: Shuttle,
    pub size: Vec3,
    pub collider: ColliderId,
}

/// Dalle qui s'effondre quand on marche dessus.
#[derive(Clone, Copy, Debug)]
pub struct Crumble {
    pub center: Vec3,
    pub size: Vec3,
    pub collider: ColliderId,
}

/// Lame circulaire mortelle qui glisse sur un rail.
#[derive(Clone, Copy, Debug)]
pub struct Blade {
    pub path: Shuttle,
    pub radius: f32,
    /// Axe de rotation.
    pub axis: Vec3,
}

/// Mécanismes d'un niveau.
#[derive(Default)]
pub struct Traps {
    pub movers: Vec<Mover>,
    pub crumbles: Vec<Crumble>,
    pub souls: Vec<Vec3>,
    pub blades: Vec<Blade>,
}

impl Traps {
    pub fn add_mover(&mut self, world: &mut CollisionWorld, path: Shuttle, size: Vec3) {
        let tag = TAG_MOVER | self.movers.len() as u64;
        let mesh = MeshData::cuboid(size, Color::WHITE);
        let collider = world.add_mesh(&mesh, Mat4::from_translation(path.at(0.0)), tag);
        self.movers.push(Mover { path, size, collider });
    }

    pub fn add_crumble(&mut self, world: &mut CollisionWorld, center: Vec3, size: Vec3) {
        let tag = TAG_CRUMBLE | self.crumbles.len() as u64;
        let collider = world.add_mesh(&MeshData::cuboid(size, Color::WHITE), Mat4::from_translation(center), tag);
        self.crumbles.push(Crumble { center, size, collider });
    }

    /// Place les plateformes mobiles pour l'instant `clock`.
    pub fn place_movers(&self, world: &mut CollisionWorld, clock: f32) {
        for m in &self.movers {
            world.set_transform(m.collider, Mat4::from_translation(m.path.at(clock)));
        }
    }
}

/// Ce qui s'est passé pendant un pas (sons et effets).
#[derive(Clone, Copy, Debug, Default)]
pub struct TrapEvents {
    pub soul: Option<Vec3>,
    /// Une dalle vient d'être touchée.
    pub cracked: bool,
    /// Un tremplin a projeté le joueur.
    pub launched: bool,
    /// Lame, lave ou vide.
    pub killed: bool,
}

/// État des mécanismes pour une partie.
#[derive(Clone, Debug, Default)]
pub struct TrapState {
    pub clock: f32,
    /// Plateforme mobile sous les pieds du joueur.
    riding: Option<usize>,
    /// Temps depuis le premier contact avec chaque dalle (négatif : intacte).
    pub cracks: Vec<f32>,
    /// Temps avant le retour de chaque âme (0 : disponible).
    pub souls: Vec<f32>,
}

impl TrapState {
    pub fn new(traps: &Traps) -> Self {
        Self {
            clock: 0.0,
            riding: None,
            cracks: vec![-1.0; traps.crumbles.len()],
            souls: vec![0.0; traps.souls.len()],
        }
    }

    pub fn is_solid(&self, crumble: usize) -> bool {
        self.cracks[crumble] < CRUMBLE_DELAY
    }

    /// Active ou non les dalles dans le monde, selon cet état.
    fn apply(&self, traps: &Traps, world: &mut CollisionWorld) {
        for (i, c) in traps.crumbles.iter().enumerate() {
            world.set_enabled(c.collider, self.is_solid(i));
        }
    }

    /// Avance d'un pas : mécanismes, puis joueur. Les plateformes mobiles doivent déjà être
    /// placées pour `clock + dt` (voir [`Traps::place_movers`]).
    pub fn step(
        &mut self,
        level: &Level,
        world: &mut CollisionWorld,
        player: &mut CharacterController,
        input: MoveInput,
        dt: f32,
    ) -> (MoveEvents, TrapEvents) {
        let traps = &level.traps;
        let mut out = TrapEvents::default();
        let before = self.clock;
        self.clock += dt;
        for t in &mut self.cracks {
            if *t >= 0.0 {
                *t += dt;
                if *t > CRUMBLE_DELAY + CRUMBLE_RETURN {
                    *t = -1.0;
                }
            }
        }
        for t in &mut self.souls {
            *t = (*t - dt).max(0.0);
        }
        self.apply(traps, world);

        // La plateforme emmène le joueur
        let carried = self.riding.map(|i| {
            let path = &traps.movers[i].path;
            path.at(self.clock) - path.at(before)
        });
        if let Some(delta) = carried {
            player.position += delta;
        }
        let ev = player.update(world, input, dt);
        if let Some(delta) = carried {
            // À l'écran, le trajet fait avec la plateforme doit rester continu.
            player.previous_position -= delta;
            if ev.jumped {
                player.velocity += Vec3::new(delta.x, delta.y.max(0.0), delta.z) / dt;
            }
        }

        // Ce qu'il y a sous les pieds
        self.riding = None;
        if player.is_grounded() && !(traps.movers.is_empty() && traps.crumbles.is_empty()) {
            let r = player.radius * 0.8;
            let under = [Vec3::ZERO, vec3(r, 0.0, 0.0), vec3(-r, 0.0, 0.0), vec3(0.0, 0.0, r), vec3(0.0, 0.0, -r)]
                .into_iter()
                .filter_map(|o| world.raycast(&Ray::new(player.position + o + Vec3::Y * 0.3, Vec3::NEG_Y), 0.55));
            for hit in under {
                let index = (hit.user & 0xffff_ffff) as usize;
                if hit.user & TAG_MOVER != 0 {
                    self.riding = Some(index);
                } else if hit.user & TAG_CRUMBLE != 0 && self.cracks[index] < 0.0 {
                    self.cracks[index] = 0.0;
                    out.cracked = true;
                }
            }
        }

        // Tremplins
        for pad in &level.pads {
            let d = player.position - pad.position;
            if vec2(d.x, d.z).length() < pad.radius && d.y.abs() < 0.45 && player.velocity.y <= 1.0 {
                let v = player.velocity;
                player.launch(vec3(v.x * 0.6 + pad.launch.x, pad.launch.y, v.z * 0.6 + pad.launch.z));
                out.launched = true;
            }
        }

        // Âmes
        let chest = player.position + Vec3::Y * (player.current_height() * 0.5);
        for (left, &at) in self.souls.iter_mut().zip(&traps.souls) {
            if *left <= 0.0 && chest.distance(at) < SOUL_RADIUS {
                *left = SOUL_RETURN;
                player.refresh_air_moves();
                out.soul = Some(at);
            }
        }

        let r = player.radius;
        let feet = player.position;
        let body = Aabb::new(feet - vec3(r, 0.0, r), feet + vec3(r, player.current_height(), r));
        out.killed = feet.y < level.kill_y
            || level.kill_boxes.iter().any(|b| b.intersects(&body))
            || traps.blades.iter().any(|b| b.touches(&body, self.clock));
        (ev, out)
    }

    /// Après une mort : le joueur ne touche plus rien, les âmes et les dalles reviennent.
    pub fn respawn(&mut self) {
        self.riding = None;
        self.cracks.fill(-1.0);
        self.souls.fill(0.0);
    }
}

impl Blade {
    fn touches(&self, body: &Aabb, clock: f32) -> bool {
        let c = self.path.at(clock);
        let closest = c.clamp(body.min, body.max);
        let d = closest - c;
        // Disque : mince le long de son axe. Un peu d'indulgence sur le rayon.
        let along = d.dot(self.axis);
        along.abs() < 0.16 && (d - self.axis * along).length() < self.radius * 0.92
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::Course;
    use crate::level::Mood;

    const DT: f32 = 1.0 / 60.0;

    fn play(
        level: &Level,
        world: &mut CollisionWorld,
        p: &mut CharacterController,
        s: &mut TrapState,
        ticks: u32,
        input: MoveInput,
    ) -> Vec<TrapEvents> {
        (0..ticks)
            .map(|_| {
                level.traps.place_movers(world, s.clock + DT);
                s.step(level, world, p, input, DT).1
            })
            .collect()
    }

    #[test]
    fn une_plateforme_transporte_le_joueur() {
        let mut world = CollisionWorld::new();
        let mut c = Course::new(None, &mut world);
        c.mover(vec3(0.0, 0.0, 0.0), vec3(6.0, 4.0, 12.0), vec3(3.0, 0.5, 3.0), 6.0, 0.0);
        let level = c.finish(Mood::Lava);
        let mut p = CharacterController::new(vec3(0.0, 0.05, 0.0));
        let mut s = TrapState::new(&level.traps);
        play(&level, &mut world, &mut p, &mut s, 180, MoveInput::default());
        let top = level.traps.movers[0].path.at(s.clock);
        assert!((p.position.x - top.x).abs() < 0.1 && (p.position.z - top.z).abs() < 0.1, "{} / {top}", p.position);
        assert!((p.position.y - top.y - 0.25).abs() < 0.12, "{} / {top}", p.position);
        // La caméra suit sans à-coup
        assert!(p.position.distance(p.previous_position) < 0.2);
    }

    #[test]
    fn une_dalle_s_effondre_puis_revient() {
        let mut world = CollisionWorld::new();
        let mut c = Course::new(None, &mut world);
        c.crumble(0.0, 0.0, 0.0, 3.0);
        let level = c.finish(Mood::Lava);
        let mut p = CharacterController::new(vec3(0.0, 0.05, 0.0));
        let mut s = TrapState::new(&level.traps);
        play(&level, &mut world, &mut p, &mut s, 20, MoveInput::default());
        assert!(p.is_grounded());
        play(&level, &mut world, &mut p, &mut s, 40, MoveInput::default());
        assert!(!p.is_grounded() && p.position.y < -0.2, "toujours debout en {}", p.position);
        play(&level, &mut world, &mut p, &mut s, 170, MoveInput::default());
        assert!(s.is_solid(0));
    }

    #[test]
    fn une_ame_recharge_et_une_lame_tue() {
        let mut world = CollisionWorld::new();
        let mut c = Course::new(None, &mut world);
        c.plat((-4.0, 4.0), (-4.0, 12.0), 0.0, 1.0);
        c.soul(0.0, 1.0, 3.0);
        c.blade(vec3(0.0, 1.0, 9.0), vec3(0.0, 1.0, 9.0), 1.0, 1.0, 0.0);
        let level = c.finish(Mood::Lava);
        let mut p = CharacterController::new(vec3(0.0, 0.05, 0.0));
        let mut s = TrapState::new(&level.traps);
        let run = MoveInput { wish_dir: Vec3::NEG_Z, ..Default::default() };
        let events = play(&level, &mut world, &mut p, &mut s, 120, run);
        let soul = events.iter().position(|e| e.soul.is_some()).expect("âme ignorée");
        let death = events.iter().position(|e| e.killed).expect("lame ignorée");
        assert!(soul < death);
        assert_eq!(events.iter().filter(|e| e.soul.is_some()).count(), 1);
    }
}
