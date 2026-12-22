//! Contrôleur de personnage FPS orienté « movement shooter ».
//!
//! Capsule verticale (approchée par 3 sphères) qui gère :
//! - marche / sprint avec accélération et friction façon Quake, contrôle en l'air ;
//! - saut avec *coyote time*, sauts en l'air (double saut) ;
//! - accroupi et **glissade** (boost de vitesse, accélère en descente) ;
//! - **wall run** (course sur les murs) et **wall jump** ;
//! - **escalade de rebords** (mantle) automatique quand on pousse contre un rebord en l'air ;
//! - **dash** (impulsion de vitesse) et **blink** (téléportation courte façon Flash).
//!
//! Le jeu appelle [`CharacterController::update`] à pas fixe et réagit aux [`MoveEvents`].

use glam::Vec3;

use crate::color::Color;
use crate::physics::{Aabb, CollisionWorld, Ray, Triangle};
use crate::render::Frame;

/// Réglages de déplacement (unités : mètres, secondes).
#[derive(Clone, Copy, Debug)]
pub struct MoveSettings {
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub crouch_speed: f32,
    /// Accélération au sol (plus c'est haut, plus c'est nerveux).
    pub ground_accel: f32,
    /// Contrôle en l'air.
    pub air_accel: f32,
    /// Zigzaguer en l'air n'accélère pas au-delà (l'élan déjà acquis est gardé).
    pub air_speed_cap: f32,
    pub friction: f32,
    /// Vitesse sous laquelle la friction s'applique « en entier » (arrêt net).
    pub stop_speed: f32,
    pub gravity: f32,
    pub jump_speed: f32,
    /// Pente maximale sur laquelle on tient debout (degrés).
    pub max_slope_deg: f32,
    /// Distance de « collage » au sol en descente (escaliers, pentes).
    pub ground_snap: f32,
    /// Délai pendant lequel on peut encore sauter après avoir quitté le sol.
    pub coyote_time: f32,

    // --- Accroupi / glissade ---
    pub crouch_height: f32,
    pub crouch_eye_height: f32,
    pub slide_enabled: bool,
    /// Vitesse minimale pour qu'un accroupissement devienne une glissade.
    pub slide_min_speed: f32,
    /// Vitesse ajoutée au début d'une glissade.
    pub slide_boost: f32,
    /// Le coup de boost ne fait pas dépasser cette vitesse (une pente, si).
    pub slide_boost_max: f32,
    pub slide_friction: f32,
    /// Délai minimal entre deux boosts de glissade.
    pub slide_boost_cooldown: f32,

    // --- Sauts ---
    /// Nombre de sauts en l'air (1 = double saut).
    pub air_jumps: u32,
    pub air_jump_speed: f32,
    pub wall_jump_enabled: bool,
    pub wall_jump_up: f32,
    pub wall_jump_out: f32,

    // --- Wall run ---
    pub wall_run_enabled: bool,
    pub wall_run_min_speed: f32,
    pub wall_run_speed: f32,
    pub wall_run_max_time: f32,
    /// Fraction de la gravité appliquée au début d'un wall run.
    pub wall_run_gravity: f32,

    // --- Escalade de rebords ---
    pub mantle_enabled: bool,
    /// Hauteur au-dessus de la tête jusqu'où on peut agripper un rebord.
    pub mantle_reach: f32,
    pub mantle_time: f32,
}

impl Default for MoveSettings {
    fn default() -> Self {
        Self {
            walk_speed: 6.5,
            sprint_speed: 10.0,
            crouch_speed: 3.5,
            ground_accel: 12.0,
            air_accel: 2.5,
            air_speed_cap: 13.0,
            friction: 7.0,
            stop_speed: 2.5,
            gravity: 22.0,
            jump_speed: 7.8,
            max_slope_deg: 50.0,
            ground_snap: 0.3,
            coyote_time: 0.12,

            crouch_height: 1.1,
            crouch_eye_height: 0.95,
            slide_enabled: true,
            slide_min_speed: 7.5,
            slide_boost: 3.5,
            slide_boost_max: 16.0,
            slide_friction: 0.9,
            slide_boost_cooldown: 0.8,

            air_jumps: 1,
            air_jump_speed: 7.2,
            wall_jump_enabled: true,
            wall_jump_up: 7.8,
            wall_jump_out: 6.5,

            wall_run_enabled: true,
            wall_run_min_speed: 6.0,
            wall_run_speed: 11.5,
            wall_run_max_time: 1.6,
            wall_run_gravity: 0.15,

            mantle_enabled: true,
            mantle_reach: 0.6,
            mantle_time: 0.24,
        }
    }
}

/// Intention de déplacement pour un pas de simulation.
#[derive(Clone, Copy, Debug, Default)]
pub struct MoveInput {
    /// Direction voulue dans le plan horizontal (longueur ≤ 1).
    pub wish_dir: Vec3,
    pub sprint: bool,
    /// Demande de saut (de préférence « tamponnée » quelques centièmes de seconde).
    pub jump: bool,
    /// Touche accroupi maintenue.
    pub crouch: bool,
}

/// Ce qui s'est passé pendant un pas (pour les effets, sons, caméra…).
#[derive(Clone, Copy, Debug, Default)]
pub struct MoveEvents {
    pub jumped: bool,
    pub air_jumped: bool,
    pub wall_jumped: bool,
    pub landed: bool,
    /// Vitesse verticale à l'atterrissage (positive).
    pub land_speed: f32,
    pub slide_started: bool,
    pub wall_run_started: bool,
    pub mantled: bool,
}

impl MoveEvents {
    /// Un saut quelconque a consommé la demande de saut.
    pub fn any_jump(&self) -> bool {
        self.jumped || self.air_jumped || self.wall_jumped
    }
}

#[derive(Clone, Copy, Debug)]
struct Mantle {
    from: Vec3,
    to: Vec3,
    t: f32,
}

#[derive(Clone, Copy, Debug)]
struct Dash {
    velocity: Vec3,
    remaining: f32,
    exit_speed: f32,
}

/// Joueur FPS.
#[derive(Clone)]
pub struct CharacterController {
    /// Position des **pieds**.
    pub position: Vec3,
    /// Position au pas précédent (pour l'interpolation d'affichage).
    pub previous_position: Vec3,
    pub velocity: Vec3,
    pub radius: f32,
    /// Hauteur debout.
    pub height: f32,
    /// Hauteur des yeux debout.
    pub eye_height: f32,
    pub settings: MoveSettings,

    grounded: bool,
    ground_normal: Vec3,
    air_time: f32,

    crouching: bool,
    sliding: bool,
    slide_cooldown: f32,
    current_height: f32,
    eye: f32,
    previous_eye: f32,

    air_jumps_left: u32,
    wall_normal: Vec3,
    wall_timer: f32,
    last_wall_jump: Option<Vec3>,
    wall_running: bool,
    wall_run_time: f32,
    wall_run_normal: Vec3,
    wall_run_lockout: Option<Vec3>,

    mantle: Option<Mantle>,
    dash: Option<Dash>,
    scratch: Vec<Triangle>,
}

impl CharacterController {
    pub fn new(feet_position: Vec3) -> Self {
        let settings = MoveSettings::default();
        Self {
            position: feet_position,
            previous_position: feet_position,
            velocity: Vec3::ZERO,
            radius: 0.35,
            height: 1.8,
            eye_height: 1.65,
            settings,
            grounded: false,
            ground_normal: Vec3::Y,
            air_time: 0.0,
            crouching: false,
            sliding: false,
            slide_cooldown: 0.0,
            current_height: 1.8,
            eye: 1.65,
            previous_eye: 1.65,
            air_jumps_left: settings.air_jumps,
            wall_normal: Vec3::ZERO,
            wall_timer: f32::MAX,
            last_wall_jump: None,
            wall_running: false,
            wall_run_time: 0.0,
            wall_run_normal: Vec3::ZERO,
            wall_run_lockout: None,
            mantle: None,
            dash: None,
            scratch: Vec::new(),
        }
    }

    // ---- État ------------------------------------------------------------------

    pub fn is_grounded(&self) -> bool {
        self.grounded
    }

    pub fn ground_normal(&self) -> Vec3 {
        self.ground_normal
    }

    pub fn is_crouching(&self) -> bool {
        self.crouching
    }

    pub fn is_sliding(&self) -> bool {
        self.sliding
    }

    pub fn is_wall_running(&self) -> bool {
        self.wall_running
    }

    /// Normale du mur sur lequel on court (pointe vers le joueur).
    pub fn wall_run_normal(&self) -> Option<Vec3> {
        self.wall_running.then_some(self.wall_run_normal)
    }

    pub fn is_mantling(&self) -> bool {
        self.mantle.is_some()
    }

    pub fn is_dashing(&self) -> bool {
        self.dash.is_some()
    }

    pub fn air_jumps_left(&self) -> u32 {
        self.air_jumps_left
    }

    /// Hauteur actuelle de la capsule (réduite quand on est accroupi).
    pub fn current_height(&self) -> f32 {
        self.current_height
    }

    pub fn horizontal_speed(&self) -> f32 {
        Vec3::new(self.velocity.x, 0.0, self.velocity.z).length()
    }

    pub fn eye_position(&self) -> Vec3 {
        self.position + Vec3::Y * self.eye
    }

    /// Position de l'œil lissée entre deux pas fixes (`alpha = ctx.time().alpha()`).
    pub fn interpolated_eye(&self, alpha: f32) -> Vec3 {
        let eye = self.previous_eye + (self.eye - self.previous_eye) * alpha;
        self.previous_position.lerp(self.position, alpha) + Vec3::Y * eye
    }

    // ---- Actions ---------------------------------------------------------------

    pub fn teleport(&mut self, feet_position: Vec3) {
        self.position = feet_position;
        self.previous_position = feet_position;
        self.velocity = Vec3::ZERO;
        self.mantle = None;
        self.dash = None;
        self.wall_running = false;
    }

    /// Rend le double saut, le wall jump et le wall run en plein vol.
    pub fn refresh_air_moves(&mut self) {
        self.air_jumps_left = self.settings.air_jumps;
        self.last_wall_jump = None;
        self.wall_run_lockout = None;
    }

    /// Projette le personnage (tremplin, explosion…).
    pub fn launch(&mut self, velocity: Vec3) {
        self.velocity = velocity;
        self.grounded = false;
        self.air_time = self.settings.coyote_time;
        self.sliding = false;
        self.wall_running = false;
        self.mantle = None;
        self.dash = None;
        self.air_jumps_left = self.settings.air_jumps;
    }

    /// Dash : vitesse constante dans `direction` pendant `duration`, sans gravité.
    /// À la fin, on garde une partie de l'élan. Un saut annule le dash.
    pub fn dash(&mut self, direction: Vec3, speed: f32, duration: f32) {
        let dir = direction.normalize_or_zero();
        if dir == Vec3::ZERO {
            return;
        }
        self.dash = Some(Dash {
            velocity: dir * speed,
            remaining: duration,
            exit_speed: self.settings.sprint_speed + 2.5,
        });
        self.wall_running = false;
        self.mantle = None;
    }

    /// Téléportation horizontale instantanée (façon Flash) : on peut traverser un mur fin,
    /// mais on n'atterrit jamais dans un obstacle. Renvoie la position d'arrivée.
    pub fn blink(&mut self, world: &CollisionWorld, direction: Vec3, distance: f32) -> Option<Vec3> {
        let dir = Vec3::new(direction.x, 0.0, direction.z).normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let mut d = distance;
        while d >= 0.5 {
            let base = self.position + dir * d;
            for lift in [0.0, 0.25, 0.5, 0.9, 1.4] {
                let p = base + Vec3::Y * lift;
                let mid = p + Vec3::Y * (self.current_height * 0.5);
                if !self.overlaps_at(world, p, self.current_height) && !world.is_inside_solid(mid) {
                    self.position = p;
                    self.previous_position = p; // pas de « glissé » à l'écran : c'est instantané
                    self.mantle = None;
                    self.wall_running = false;
                    return Some(p);
                }
            }
            d -= 0.25;
        }
        None
    }

    /// La capsule (pieds en `feet`, hauteur `height`) chevauche-t-elle le décor ?
    pub fn overlaps_at(&self, world: &CollisionWorld, feet: Vec3, height: f32) -> bool {
        let r = self.radius;
        let query = Aabb::new(feet - Vec3::splat(r), feet + Vec3::new(r, height + r, r));
        let limit = (r - 0.02) * (r - 0.02);
        !world.each_triangle(&query, |t| {
            ![r, height * 0.5, height - r]
                .iter()
                .any(|&o| (feet + Vec3::Y * o - t.closest_point(feet + Vec3::Y * o)).length_squared() < limit)
        })
    }

    fn sphere_center(&self, k: usize) -> Vec3 {
        let h = self.current_height;
        let offsets = [self.radius, h * 0.5, h - self.radius];
        self.position + Vec3::Y * offsets[k]
    }

    // ---- Simulation ------------------------------------------------------------

    /// Avance la simulation d'un pas fixe.
    pub fn update(&mut self, world: &CollisionWorld, input: MoveInput, dt: f32) -> MoveEvents {
        let mut ev = MoveEvents::default();
        self.previous_position = self.position;
        self.previous_eye = self.eye;
        let s = self.settings;

        // --- Escalade en cours : animation scriptée ---
        if let Some(mut m) = self.mantle {
            m.t += dt / s.mantle_time;
            let k = m.t.min(1.0);
            let up = 1.0 - (1.0 - k).powi(3); // on monte d'abord…
            let fwd = k * k * (3.0 - 2.0 * k); // …puis on avance
            self.position = Vec3::new(
                m.from.x + (m.to.x - m.from.x) * fwd,
                m.from.y + (m.to.y - m.from.y) * up,
                m.from.z + (m.to.z - m.from.z) * fwd,
            );
            if m.t >= 1.0 {
                let dir = Vec3::new(m.to.x - m.from.x, 0.0, m.to.z - m.from.z).normalize_or_zero();
                self.velocity = dir * s.walk_speed * 0.6;
                self.mantle = None;
                self.grounded = true;
                self.land_reset();
            } else {
                self.mantle = Some(m);
            }
            self.update_eye(dt);
            return ev;
        }

        self.slide_cooldown -= dt;

        let mut wish = Vec3::new(input.wish_dir.x, 0.0, input.wish_dir.z);
        let wish_amount = wish.length().min(1.0);
        wish = wish.normalize_or_zero();

        // --- Accroupi / glissade ---
        if input.crouch {
            if !self.crouching {
                self.crouching = true;
                if self.grounded && self.horizontal_speed() >= s.slide_min_speed {
                    self.start_slide(&mut ev);
                }
            }
        } else if self.crouching && !self.overlaps_at(world, self.position, self.height) {
            self.crouching = false;
            self.sliding = false;
        }
        if self.sliding && (!self.crouching || (self.grounded && self.horizontal_speed() < s.crouch_speed + 0.5)) {
            self.sliding = false;
        }
        self.current_height = if self.crouching { s.crouch_height } else { self.height };

        // --- Dash (un saut l'annule) ---
        if let Some(mut d) = self.dash {
            d.remaining -= dt;
            if d.remaining <= 0.0 || input.jump {
                let dir = d.velocity.normalize_or_zero();
                self.velocity = dir * d.velocity.length().min(d.exit_speed);
                self.velocity.y = self.velocity.y.min(2.0);
                self.dash = None;
            } else {
                self.velocity = d.velocity;
                self.dash = Some(d);
            }
        }
        let dashing = self.dash.is_some();

        if !dashing {
            // --- Wall run : arrêt / démarrage (contact mesuré au pas précédent) ---
            self.update_wall_run(&input, wish, &mut ev, dt);

            // --- Vitesse horizontale ---
            let target_speed = if self.crouching && !self.sliding {
                s.crouch_speed
            } else if input.sprint {
                s.sprint_speed
            } else {
                s.walk_speed
            } * wish_amount;

            if self.wall_running {
                let n = self.wall_run_normal;
                let mut vh = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
                vh -= n * vh.dot(n);
                let mut dir = vh.normalize_or_zero();
                if dir == Vec3::ZERO {
                    dir = (wish - n * wish.dot(n)).normalize_or_zero();
                }
                let mut speed = vh.length();
                speed += (s.wall_run_speed - speed).max(0.0) * (3.0 * dt).min(1.0);
                let v = dir * speed - n * 0.8; // léger appui contre le mur
                self.velocity.x = v.x;
                self.velocity.z = v.z;
            } else if self.grounded && self.sliding {
                let speed = self.horizontal_speed();
                if speed > 1e-4 {
                    let k = (speed - speed * s.slide_friction * dt).max(0.0) / speed;
                    self.velocity.x *= k;
                    self.velocity.z *= k;
                }
                // La pente accélère la glissade.
                let n = self.ground_normal;
                let downhill = Vec3::NEG_Y - n * n.dot(Vec3::NEG_Y);
                self.velocity.x += downhill.x * s.gravity * dt;
                self.velocity.z += downhill.z * s.gravity * dt;
                // Léger contrôle de la direction.
                if wish != Vec3::ZERO {
                    let vh = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
                    let dir = (vh.normalize_or_zero() + wish * 2.0 * dt).normalize_or_zero();
                    let v = dir * vh.length();
                    self.velocity.x = v.x;
                    self.velocity.z = v.z;
                }
            } else if self.grounded {
                let speed = self.horizontal_speed();
                if speed > 1e-4 {
                    let drop = speed.max(s.stop_speed) * s.friction * dt;
                    let k = (speed - drop).max(0.0) / speed;
                    self.velocity.x *= k;
                    self.velocity.z *= k;
                }
                accelerate(&mut self.velocity, wish, target_speed, s.ground_accel, dt);
            } else {
                let cap = self.horizontal_speed().max(s.air_speed_cap);
                accelerate(&mut self.velocity, wish, target_speed, s.air_accel, dt);
                let speed = self.horizontal_speed();
                if speed > cap {
                    self.velocity.x *= cap / speed;
                    self.velocity.z *= cap / speed;
                }
            }

            // --- Sauts ---
            if input.jump {
                self.try_jump(wish, &mut ev);
            }

            // --- Gravité ---
            let g = if self.wall_running {
                let k = (self.wall_run_time / s.wall_run_max_time).clamp(0.0, 1.0);
                s.gravity * (s.wall_run_gravity + (1.0 - s.wall_run_gravity) * k * k)
            } else {
                s.gravity
            };
            self.velocity.y -= g * dt;
            if self.wall_running {
                self.velocity.y = self.velocity.y.max(-3.0);
            }
        }

        // --- Déplacement par sous-pas (évite de traverser les murs fins) ---
        let was_grounded = self.grounded;
        let fall_speed = -self.velocity.y;
        self.grounded = false;
        let motion = self.velocity * dt;
        let max_step = self.radius * 0.5;
        let steps = ((motion.length() / max_step).ceil() as usize).clamp(1, 24);
        let step = motion / steps as f32;
        for _ in 0..steps {
            self.position += step;
            self.resolve(world);
        }

        // --- Snap au sol : on reste collé en descendant une pente / une marche ---
        if was_grounded && !self.grounded && !ev.any_jump() && !dashing && self.velocity.y <= 0.0 {
            let (saved_pos, saved_vel) = (self.position, self.velocity);
            self.position.y -= s.ground_snap;
            self.resolve(world);
            if !self.grounded {
                self.position = saved_pos;
                self.velocity = saved_vel;
            }
        }

        // --- Atterrissage ---
        if self.grounded && !was_grounded {
            ev.landed = true;
            ev.land_speed = fall_speed.max(0.0);
            self.land_reset();
            if self.crouching && self.horizontal_speed() >= s.slide_min_speed {
                self.start_slide(&mut ev);
            }
        }

        // --- Murs proches (wall run / wall jump / escalade) ---
        if !self.grounded {
            match self.probe_wall(world) {
                Some(n) => {
                    self.wall_normal = n;
                    self.wall_timer = 0.0;
                    if self.wall_running {
                        self.wall_run_normal = n;
                    }
                }
                None => self.wall_timer += dt,
            }
            if s.mantle_enabled && !dashing && self.wall_timer == 0.0 && self.velocity.y < 3.0 {
                if wish.dot(-self.wall_normal) > 0.5 {
                    if let Some(target) = self.find_ledge(world, self.wall_normal) {
                        self.mantle = Some(Mantle { from: self.position, to: target, t: 0.0 });
                        self.velocity = Vec3::ZERO;
                        self.wall_running = false;
                        ev.mantled = true;
                    }
                }
            }
        } else {
            self.wall_timer = f32::MAX;
        }

        if self.grounded {
            self.air_time = 0.0;
        } else {
            self.air_time += dt;
        }
        self.update_eye(dt);
        ev
    }

    fn start_slide(&mut self, ev: &mut MoveEvents) {
        if !self.settings.slide_enabled {
            return;
        }
        self.sliding = true;
        ev.slide_started = true;
        if self.slide_cooldown <= 0.0 {
            let vh = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
            let room = (self.settings.slide_boost_max - vh.length()).max(0.0);
            let boost = vh.normalize_or_zero() * self.settings.slide_boost.min(room);
            self.velocity += boost;
            self.slide_cooldown = self.settings.slide_boost_cooldown;
        }
    }

    fn land_reset(&mut self) {
        self.air_jumps_left = self.settings.air_jumps;
        self.last_wall_jump = None;
        self.wall_run_lockout = None;
        self.wall_running = false;
    }

    fn try_jump(&mut self, wish: Vec3, ev: &mut MoveEvents) {
        let s = self.settings;
        let near_wall = self.wall_running || self.wall_timer < 0.15;
        let wall_n = if self.wall_running { self.wall_run_normal } else { self.wall_normal };

        if !self.wall_running && (self.grounded || self.air_time < s.coyote_time) {
            // Saut normal (en glissade, on garde toute la vitesse).
            self.velocity.y = s.jump_speed;
            self.grounded = false;
            self.air_time = s.coyote_time;
            self.sliding = false;
            ev.jumped = true;
        } else if s.wall_jump_enabled && near_wall && self.last_wall_jump.is_none_or(|l| l.dot(wall_n) < 0.7) {
            // Wall jump : on garde la vitesse le long du mur, on repousse vers l'extérieur.
            let vh = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
            let along = vh - wall_n * vh.dot(wall_n);
            self.velocity = along + wall_n * s.wall_jump_out + wish * 1.5;
            self.velocity.y = s.wall_jump_up;
            self.last_wall_jump = Some(wall_n);
            if self.wall_running {
                self.wall_run_lockout = Some(wall_n);
            }
            self.wall_running = false;
            self.wall_timer = f32::MAX;
            self.air_jumps_left = s.air_jumps;
            ev.wall_jumped = true;
        } else if self.air_jumps_left > 0 {
            // Saut en l'air : permet aussi de changer de direction.
            self.air_jumps_left -= 1;
            self.velocity.y = s.air_jump_speed;
            if wish != Vec3::ZERO {
                let speed = self.horizontal_speed().max(s.walk_speed * 0.8);
                self.velocity.x = wish.x * speed;
                self.velocity.z = wish.z * speed;
            }
            ev.air_jumped = true;
        }
    }

    fn update_wall_run(&mut self, input: &MoveInput, wish: Vec3, ev: &mut MoveEvents, dt: f32) {
        let s = self.settings;
        if self.wall_running {
            self.wall_run_time += dt;
            let n = self.wall_run_normal;
            let stop = self.grounded
                || self.wall_timer > 0.1
                || self.wall_run_time > s.wall_run_max_time
                || self.horizontal_speed() < s.wall_run_min_speed * 0.6
                || wish.dot(n) > 0.5
                || input.crouch;
            if stop {
                self.wall_running = false;
                self.wall_run_lockout = Some(n);
            }
            return;
        }

        if !s.wall_run_enabled || self.grounded || self.wall_timer > 0.05 || wish == Vec3::ZERO {
            return;
        }
        let n = self.wall_normal;
        if self.wall_run_lockout.is_some_and(|l| l.dot(n) > 0.7) {
            return;
        }
        let vh = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
        let along = (vh - n * vh.dot(n)).length();
        if along >= s.wall_run_min_speed && wish.dot(n) < 0.3 && self.air_time > 0.05 {
            self.wall_running = true;
            self.wall_run_time = 0.0;
            self.wall_run_normal = n;
            self.velocity.y = self.velocity.y.max(1.0);
            self.air_jumps_left = s.air_jumps;
            self.sliding = false;
            ev.wall_run_started = true;
        }
    }

    /// Mur quasi vertical à portée de main (normale horizontale vers le joueur).
    fn probe_wall(&mut self, world: &CollisionWorld) -> Option<Vec3> {
        let reach = self.radius + 0.2;
        let center = self.position + Vec3::Y * (self.current_height * 0.5);
        let half = Vec3::new(reach, self.current_height * 0.5, reach);
        let mut tris = std::mem::take(&mut self.scratch);
        tris.clear();
        world.query_triangles(&Aabb::from_center_half_extents(center, half), &mut tris);
        let mut best: Option<(f32, Vec3)> = None;
        for t in &tris {
            if t.normal.y.abs() > 0.35 {
                continue;
            }
            let mut d = center - t.closest_point(center);
            d.y = 0.0;
            let dist = d.length();
            if dist > 1e-4 && dist < reach && best.is_none_or(|(b, _)| dist < b) {
                best = Some((dist, d / dist));
            }
        }
        self.scratch = tris;
        best.map(|(_, n)| n)
    }

    /// Cherche un rebord praticable devant le joueur (mur de normale `n`).
    fn find_ledge(&self, world: &CollisionWorld, n: Vec3) -> Option<Vec3> {
        let s = self.settings;
        let probe = self.position - n * (self.radius + 0.45);
        let top = self.position.y + self.height + s.mantle_reach;
        let ray = Ray::new(Vec3::new(probe.x, top, probe.z), Vec3::NEG_Y);
        let hit = world.raycast(&ray, self.height + s.mantle_reach - 0.5)?;
        if hit.normal.y < 0.7 {
            return None;
        }
        let target = Vec3::new(probe.x, hit.point.y + 0.02, probe.z);
        let lifted = Vec3::new(self.position.x, target.y, self.position.z);
        let free = |h: f32| !self.overlaps_at(world, target, h) && !self.overlaps_at(world, lifted, h);
        free(self.current_height).then_some(target)
    }

    fn update_eye(&mut self, dt: f32) {
        let target = if self.crouching { self.settings.crouch_eye_height } else { self.eye_height };
        self.eye += (target - self.eye) * (dt * 14.0).min(1.0);
    }

    /// Repousse la capsule hors des triangles qu'elle pénètre.
    fn resolve(&mut self, world: &CollisionWorld) {
        let r = self.radius;
        let m = r + 0.1;
        let query = Aabb::new(
            self.position - Vec3::splat(m),
            self.position + Vec3::new(m, self.current_height + m, m),
        );
        let mut tris = std::mem::take(&mut self.scratch);
        tris.clear();
        world.query_triangles(&query, &mut tris);

        let min_ground_y = self.settings.max_slope_deg.to_radians().cos();
        for _ in 0..4 {
            let mut pushed = false;
            for tri in &tris {
                for k in 0..3 {
                    let center = self.sphere_center(k);
                    let delta = center - tri.closest_point(center);
                    let dist_sq = delta.length_squared();
                    if dist_sq >= r * r {
                        continue;
                    }
                    let dist = dist_sq.sqrt();
                    let normal = if dist > 1e-5 { delta / dist } else { tri.normal };
                    let depth = r - dist;
                    if normal.y >= min_ground_y {
                        // Sol praticable : on remonte verticalement, sans glisser dans la pente.
                        self.position.y += depth / normal.y;
                        self.grounded = true;
                        self.ground_normal = normal;
                        if self.velocity.y < 0.0 {
                            self.velocity.y = 0.0;
                        }
                    } else {
                        // Mur / plafond : on repousse et on retire la vitesse « dans » la surface.
                        self.position += normal * depth;
                        let vn = self.velocity.dot(normal);
                        if vn < 0.0 {
                            self.velocity -= normal * vn;
                        }
                    }
                    pushed = true;
                }
            }
            if !pushed {
                break;
            }
        }
        self.scratch = tris;
    }

    /// Dessine la capsule (3 cercles par sphère).
    pub fn debug_draw(&self, frame: &mut Frame, color: Color) {
        for k in 0..3 {
            let c = self.sphere_center(k);
            let n = 16;
            for i in 0..n {
                let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
                let (s0, c0) = a0.sin_cos();
                let (s1, c1) = a1.sin_cos();
                let r = self.radius;
                frame.line(c + Vec3::new(c0, 0.0, s0) * r, c + Vec3::new(c1, 0.0, s1) * r, color);
                frame.line(c + Vec3::new(c0, s0, 0.0) * r, c + Vec3::new(c1, s1, 0.0) * r, color);
                frame.line(c + Vec3::new(0.0, c0, s0) * r, c + Vec3::new(0.0, c1, s1) * r, color);
            }
        }
        if self.wall_timer == 0.0 {
            let c = self.sphere_center(1);
            frame.line(c, c + self.wall_normal, Color::hex(0x40a0ff));
        }
    }
}

fn accelerate(velocity: &mut Vec3, wish: Vec3, target_speed: f32, accel: f32, dt: f32) {
    if target_speed <= 0.0 || wish == Vec3::ZERO {
        return;
    }
    let current = velocity.dot(wish);
    let add = target_speed - current;
    if add <= 0.0 {
        return;
    }
    *velocity += wish * (accel * target_speed * dt).min(add);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::MeshData;
    use glam::{vec2, vec3, Mat4};

    const DT: f32 = 1.0 / 60.0;

    fn floor_world() -> CollisionWorld {
        let mut w = CollisionWorld::new();
        w.add_mesh(&MeshData::plane(vec2(200.0, 200.0), Color::WHITE), Mat4::IDENTITY, 0);
        w
    }

    fn run(c: &mut CharacterController, w: &CollisionWorld, input: MoveInput, seconds: f32) -> MoveEvents {
        let mut all = MoveEvents::default();
        for _ in 0..(seconds / DT).round() as usize {
            let e = c.update(w, input, DT);
            all.jumped |= e.jumped;
            all.air_jumped |= e.air_jumped;
            all.wall_jumped |= e.wall_jumped;
            all.landed |= e.landed;
            all.slide_started |= e.slide_started;
            all.wall_run_started |= e.wall_run_started;
            all.mantled |= e.mantled;
        }
        all
    }

    fn forward(dir: Vec3) -> MoveInput {
        MoveInput { wish_dir: dir, ..Default::default() }
    }

    fn standing(w: &CollisionWorld, at: Vec3) -> CharacterController {
        let mut c = CharacterController::new(at);
        run(&mut c, w, MoveInput::default(), 0.3);
        c
    }

    #[test]
    fn tombe_et_tient_sur_le_sol() {
        let w = floor_world();
        let mut c = CharacterController::new(vec3(0.0, 5.0, 0.0));
        let ev = run(&mut c, &w, MoveInput::default(), 2.0);
        assert!(ev.landed && c.is_grounded());
        assert!(c.position.y.abs() < 0.02, "y = {}", c.position.y);
    }

    #[test]
    fn marche_a_la_bonne_vitesse() {
        let w = floor_world();
        let mut c = standing(&w, Vec3::ZERO);
        run(&mut c, &w, forward(Vec3::NEG_Z), 1.5);
        let speed = c.horizontal_speed();
        assert!((speed - c.settings.walk_speed).abs() < 0.3, "vitesse = {speed}");
    }

    #[test]
    fn saute_puis_retombe() {
        let w = floor_world();
        let mut c = standing(&w, Vec3::ZERO);
        assert!(c.update(&w, MoveInput { jump: true, ..Default::default() }, DT).jumped);
        let mut max_y: f32 = 0.0;
        for _ in 0..120 {
            c.update(&w, MoveInput::default(), DT);
            max_y = max_y.max(c.position.y);
        }
        assert!(max_y > 1.0, "hauteur de saut = {max_y}");
        assert!(c.is_grounded() && c.position.y.abs() < 0.02);
    }

    #[test]
    fn double_saut() {
        let w = floor_world();
        let mut c = standing(&w, Vec3::ZERO);
        c.update(&w, MoveInput { jump: true, ..Default::default() }, DT);
        run(&mut c, &w, MoveInput::default(), 0.3);
        let e = c.update(&w, MoveInput { jump: true, ..Default::default() }, DT);
        assert!(e.air_jumped);
        assert_eq!(c.air_jumps_left(), 0);
        // Plus de saut disponible ensuite.
        run(&mut c, &w, MoveInput::default(), 0.1);
        assert!(!c.update(&w, MoveInput { jump: true, ..Default::default() }, DT).any_jump());
    }

    #[test]
    fn bloque_par_un_mur() {
        let mut w = floor_world();
        w.add_box(vec3(0.0, 1.5, -3.0), vec3(10.0, 3.0, 1.0), 0); // face avant en z = -2.5
        let mut c = standing(&w, Vec3::ZERO);
        run(&mut c, &w, forward(Vec3::NEG_Z), 3.0);
        assert!(c.position.z > -2.5 + c.radius - 0.02, "z = {}", c.position.z);
        assert!(c.position.z < -2.0, "devrait être contre le mur, z = {}", c.position.z);
    }

    #[test]
    fn monte_une_rampe() {
        let mut w = floor_world();
        w.add_mesh(&MeshData::ramp(vec3(3.0, 4.0, 8.0), Color::WHITE), Mat4::from_translation(vec3(0.0, 2.0, -6.0)), 0);
        let mut c = standing(&w, Vec3::ZERO);
        run(&mut c, &w, forward(Vec3::NEG_Z), 1.4);
        assert!(c.is_grounded());
        assert!(c.position.y > 1.5, "y = {}, z = {}", c.position.y, c.position.z);
    }

    #[test]
    fn ne_glisse_pas_a_l_arret_sur_une_pente() {
        let mut w = CollisionWorld::new();
        w.add_mesh(&MeshData::ramp(vec3(10.0, 4.0, 10.0), Color::WHITE), Mat4::IDENTITY, 0);
        let mut c = CharacterController::new(vec3(0.0, 2.0, 0.0));
        run(&mut c, &w, MoveInput::default(), 1.0);
        let start = c.position;
        run(&mut c, &w, MoveInput::default(), 2.0);
        assert!(c.is_grounded());
        assert!(c.position.distance(start) < 0.01, "a glissé de {}", c.position.distance(start));
    }

    #[test]
    fn accroupi_sous_un_plafond_bas() {
        let mut w = floor_world();
        w.add_box(vec3(0.0, 1.6, -4.0), vec3(4.0, 0.4, 4.0), 0); // plafond à 1.4 m
        let mut c = standing(&w, vec3(0.0, 0.0, 0.0));
        let crouch = MoveInput { wish_dir: Vec3::NEG_Z, crouch: true, ..Default::default() };
        run(&mut c, &w, crouch, 1.5);
        assert!(c.position.z < -2.5, "z = {}", c.position.z);
        // Sous le plafond, on ne peut pas se relever.
        run(&mut c, &w, MoveInput::default(), 0.5);
        assert!(c.is_crouching());
    }

    #[test]
    fn glissade_donne_un_boost() {
        let w = floor_world();
        let mut c = standing(&w, Vec3::ZERO);
        run(&mut c, &w, MoveInput { wish_dir: Vec3::NEG_Z, sprint: true, ..Default::default() }, 1.5);
        let before = c.horizontal_speed();
        let e = c.update(&w, MoveInput { wish_dir: Vec3::NEG_Z, sprint: true, crouch: true, ..Default::default() }, DT);
        assert!(e.slide_started && c.is_sliding());
        assert!(c.horizontal_speed() > before + 2.0);
        // La glissade finit par ralentir puis s'arrêter.
        run(&mut c, &w, MoveInput { crouch: true, ..Default::default() }, 4.0);
        assert!(!c.is_sliding());
    }

    #[test]
    fn wall_jump_repousse_du_mur() {
        let mut w = floor_world();
        w.add_box(vec3(0.0, 5.0, -1.0), vec3(10.0, 10.0, 1.0), 0); // face en z = -0.5
        let mut c = standing(&w, vec3(0.0, 0.0, 0.5));
        c.update(&w, MoveInput { jump: true, ..Default::default() }, DT);
        c.air_jumps_left = 0;
        run(&mut c, &w, forward(Vec3::NEG_Z), 0.25);
        let e = c.update(&w, MoveInput { jump: true, wish_dir: Vec3::NEG_Z, ..Default::default() }, DT);
        assert!(e.wall_jumped, "wall jump attendu");
        assert!(c.velocity.z > 3.0 && c.velocity.y > 5.0, "vitesse = {}", c.velocity);
        // Pas deux fois de suite sur le même mur.
        run(&mut c, &w, forward(Vec3::NEG_Z), 0.2);
        c.air_jumps_left = 0;
        assert!(!c.update(&w, MoveInput { jump: true, ..Default::default() }, DT).wall_jumped);
    }

    #[test]
    fn escalade_un_rebord() {
        let mut w = floor_world();
        w.add_box(vec3(0.0, 1.1, -7.0), vec3(4.0, 2.2, 10.0), 0); // bloc de 2.2 m, face en z = -2
        let mut c = standing(&w, Vec3::ZERO);
        c.update(&w, MoveInput { jump: true, wish_dir: Vec3::NEG_Z, ..Default::default() }, DT);
        let ev = run(&mut c, &w, forward(Vec3::NEG_Z), 1.2);
        assert!(ev.mantled, "escalade attendue");
        assert!(c.position.y > 2.1 && c.is_grounded(), "pos = {}", c.position);
    }

    #[test]
    fn wall_run_ralentit_la_chute() {
        let mut w = floor_world();
        w.add_box(vec3(-1.0, 5.0, -20.0), vec3(1.0, 10.0, 60.0), 0); // mur à gauche, face en x = -0.5
        let mut c = standing(&w, vec3(0.0, 0.0, 0.0));
        run(&mut c, &w, MoveInput { wish_dir: Vec3::NEG_Z, sprint: true, ..Default::default() }, 1.0);
        c.update(&w, MoveInput { jump: true, wish_dir: Vec3::NEG_Z, sprint: true, ..Default::default() }, DT);
        let ev = run(&mut c, &w, MoveInput { wish_dir: vec3(-0.3, 0.0, -1.0).normalize(), sprint: true, ..Default::default() }, 0.4);
        assert!(ev.wall_run_started, "wall run attendu");
        assert!(c.is_wall_running());
        let y0 = c.position.y;
        run(&mut c, &w, MoveInput { wish_dir: Vec3::NEG_Z, sprint: true, ..Default::default() }, 0.4);
        assert!(c.position.y > y0 - 0.8, "chute trop rapide : {} -> {}", y0, c.position.y);
    }

    #[test]
    fn zigzaguer_en_l_air_n_accelere_pas_sans_limite() {
        let world = CollisionWorld::new();
        let mut c = CharacterController::new(Vec3::ZERO);
        c.velocity = vec3(0.0, 0.0, -10.0);
        for i in 0..600 {
            let side = if (i / 6) % 2 == 0 { 1.0 } else { -1.0 };
            let wish = glam::Quat::from_rotation_y(side * 1.05) * Vec3::NEG_Z;
            c.update(&world, MoveInput { wish_dir: wish, sprint: true, ..Default::default() }, 1.0 / 60.0);
        }
        assert!(c.horizontal_speed() < 13.01, "{}", c.horizontal_speed());
        // Un élan plus grand (pente, tremplin) n'est pas freiné
        c.velocity = vec3(0.0, 0.0, -20.0);
        c.update(&world, MoveInput { wish_dir: Vec3::NEG_Z, sprint: true, ..Default::default() }, 1.0 / 60.0);
        assert!((c.horizontal_speed() - 20.0).abs() < 0.01);
    }

    #[test]
    fn dash_avance_vite() {
        let w = floor_world();
        let mut c = standing(&w, Vec3::ZERO);
        c.dash(Vec3::NEG_Z, 24.0, 0.15);
        run(&mut c, &w, MoveInput::default(), 0.2);
        assert!(c.position.z < -3.0, "z = {}", c.position.z);
        assert!(!c.is_dashing());
    }

    #[test]
    fn blink_traverse_un_mur_fin() {
        let mut w = floor_world();
        w.add_box(vec3(0.0, 2.0, -3.0), vec3(10.0, 4.0, 0.5), 0);
        let mut c = standing(&w, Vec3::ZERO);
        let p = c.blink(&w, Vec3::NEG_Z, 7.0).expect("blink");
        assert!(p.z < -6.5, "arrivée = {p}");
    }

    #[test]
    fn blink_s_arrete_avant_un_gros_bloc() {
        let mut w = floor_world();
        w.add_box(vec3(0.0, 5.0, -15.0), vec3(10.0, 10.0, 20.0), 0); // face en z = -5
        let mut c = standing(&w, Vec3::ZERO);
        let p = c.blink(&w, Vec3::NEG_Z, 7.0).expect("blink");
        assert!(p.z > -5.0 + c.radius - 0.05 && p.z < -4.0, "arrivée = {p}");
    }
}
