//! Mode Horde : des vagues de démons attaquent le joueur dans l'arène.
//!
//! - **Rampant** : rapide, attaque au corps à corps après un court élan (on voit venir le coup).
//! - **Œil** : vole à distance et tire des boules de feu (lentes : on peut les esquiver).
//! - **Brute** : lente, très résistante, coup dévastateur qui projette le joueur.
//!
//! La logique est ici, indépendante du rendu (testable) ; le jeu affiche et joue les sons
//! à partir des [`HordeEvent`].

use std::f32::consts::TAU;

use fastfps_engine::noise::Rng;
use fastfps_engine::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnemyKind {
    Ghoul,
    Eye,
    Brute,
}

/// Caractéristiques d'un type d'ennemi.
pub struct Stats {
    pub hp: f32,
    pub speed: f32,
    pub radius: f32,
    pub height: f32,
    /// Distance à laquelle il commence son attaque.
    pub engage: f32,
    /// Portée réelle du coup.
    pub reach: f32,
    pub windup: f32,
    pub recover: f32,
    pub damage: f32,
    pub score: u32,
}

pub fn stats(kind: EnemyKind) -> Stats {
    match kind {
        EnemyKind::Ghoul => Stats {
            hp: 4.0,
            speed: 7.0,
            radius: 0.4,
            height: 1.6,
            engage: 2.0,
            reach: 2.7,
            windup: 0.45,
            recover: 0.7,
            damage: 12.0,
            score: 100,
        },
        EnemyKind::Brute => Stats {
            hp: 16.0,
            speed: 4.2,
            radius: 0.7,
            height: 2.6,
            engage: 2.8,
            reach: 3.6,
            windup: 0.85,
            recover: 1.0,
            damage: 28.0,
            score: 400,
        },
        EnemyKind::Eye => Stats {
            hp: 3.0,
            speed: 7.5,
            radius: 0.65,
            height: 1.3,
            engage: 30.0,
            reach: 0.0,
            windup: 0.6,
            recover: 0.0,
            damage: 10.0,
            score: 150,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EnemyState {
    /// Sort de terre / apparaît (ne bouge pas encore).
    Spawning(f32),
    Chase,
    /// Prépare son coup (ou son tir) : c'est le moment d'esquiver.
    Windup(f32),
    Recover(f32),
}

pub struct Enemy {
    pub kind: EnemyKind,
    /// Corps physique (ennemis au sol).
    pub body: CharacterController,
    /// Position des pieds (au sol) ou du centre (œil).
    pub pos: Vec3,
    pub vel: Vec3,
    pub hp: f32,
    pub state: EnemyState,
    /// Temps restant de l'éclair blanc quand il est touché.
    pub hurt: f32,
    /// Orientation (radians, 0 = regarde vers -Z).
    pub facing: f32,
    pub anim: f32,
    stuck: f32,
    detour: f32,
    detour_dir: f32,
    fire_timer: f32,
    orbit: f32,
}

impl Enemy {
    fn new(kind: EnemyKind, pos: Vec3, rng: &mut Rng) -> Self {
        let st = stats(kind);
        let mut body = CharacterController::new(pos);
        body.radius = st.radius;
        body.height = st.height;
        body.settings.walk_speed = st.speed;
        body.settings.sprint_speed = st.speed;
        body.settings.ground_accel = 10.0;
        body.settings.air_jumps = 0;
        body.settings.slide_enabled = false;
        body.settings.wall_run_enabled = false;
        body.settings.wall_jump_enabled = false;
        body.settings.mantle_enabled = false;
        Self {
            kind,
            body,
            pos,
            vel: Vec3::ZERO,
            hp: st.hp,
            state: EnemyState::Spawning(0.7),
            hurt: 0.0,
            facing: 0.0,
            anim: rng.range(0.0, TAU),
            stuck: 0.0,
            detour: 0.0,
            detour_dir: 1.0,
            fire_timer: rng.range(1.5, 2.5),
            orbit: if rng.chance(0.5) { 1.0 } else { -1.0 },
        }
    }

    /// Sphères de collision pour les tirs (centre, rayon).
    pub fn hit_spheres(&self) -> Vec<(Vec3, f32)> {
        match self.kind {
            EnemyKind::Eye => vec![(self.pos, 0.65)],
            EnemyKind::Ghoul => vec![(self.pos + Vec3::Y * 0.5, 0.42), (self.pos + Vec3::Y * 1.2, 0.42)],
            EnemyKind::Brute => vec![
                (self.pos + Vec3::Y * 0.8, 0.75),
                (self.pos + Vec3::Y * 1.6, 0.8),
                (self.pos + Vec3::Y * 2.3, 0.6),
            ],
        }
    }

    /// Point visé par les effets (tête / centre).
    pub fn center(&self) -> Vec3 {
        match self.kind {
            EnemyKind::Eye => self.pos,
            EnemyKind::Ghoul => self.pos + Vec3::Y * 1.0,
            EnemyKind::Brute => self.pos + Vec3::Y * 1.6,
        }
    }

    pub fn hp_fraction(&self) -> f32 {
        (self.hp / stats(self.kind).hp).clamp(0.0, 1.0)
    }
}

pub struct Projectile {
    pub pos: Vec3,
    pub vel: Vec3,
    pub life: f32,
}

pub struct Pickup {
    pub pos: Vec3,
    pub life: f32,
    pub heal: f32,
}

/// Ce qui s'est passé pendant un pas (sons, effets, dégâts).
#[derive(Clone, Copy, Debug)]
pub enum HordeEvent {
    WaveIncoming,
    WaveStarted(u32),
    WaveCleared(u32),
    Spawned(Vec3, EnemyKind),
    /// Un ennemi prépare son attaque.
    Windup(Vec3, EnemyKind),
    PlayerHit { damage: f32, from: Vec3, knockback: Vec3 },
    Shot(Vec3),
    Explosion(Vec3),
    Healed(Vec3, f32),
}

/// Ce que l'IA sait du joueur.
#[derive(Clone, Copy, Debug)]
pub struct PlayerView {
    pub feet: Vec3,
    pub eye: Vec3,
    pub velocity: Vec3,
}

/// Mort d'un ennemi (pour les effets et le score).
#[derive(Clone, Copy, Debug)]
pub struct Kill {
    pub pos: Vec3,
    pub kind: EnemyKind,
    pub score: u32,
}

const BREAK_TIME: f32 = 6.0;
const FIREBALL_SPEED: f32 = 15.0;

pub struct Horde {
    pub enemies: Vec<Enemy>,
    pub projectiles: Vec<Projectile>,
    pub pickups: Vec<Pickup>,
    pub wave: u32,
    /// Compte à rebours avant la prochaine vague (0 = vague en cours).
    pub countdown: f32,
    pub kills: u32,
    pub score: u32,
    queue: Vec<EnemyKind>,
    spawn_timer: f32,
    rng: Rng,
}

impl Horde {
    pub fn new(seed: u64) -> Self {
        Self {
            enemies: Vec::new(),
            projectiles: Vec::new(),
            pickups: Vec::new(),
            wave: 0,
            countdown: 4.0,
            kills: 0,
            score: 0,
            queue: Vec::new(),
            spawn_timer: 0.0,
            rng: Rng::new(seed),
        }
    }

    /// Ennemis encore à vaincre dans la vague (vivants + à venir).
    pub fn remaining(&self) -> usize {
        self.enemies.len() + self.queue.len()
    }

    /// Composition d'une vague.
    pub fn composition(wave: u32) -> Vec<EnemyKind> {
        let ghouls = 2 + 2 * wave;
        let eyes = if wave >= 2 { wave / 2 + 1 } else { 0 };
        let brutes = if wave >= 3 { (wave - 1) / 2 } else { 0 };
        let mut v = Vec::new();
        v.extend(std::iter::repeat_n(EnemyKind::Ghoul, ghouls as usize));
        v.extend(std::iter::repeat_n(EnemyKind::Eye, eyes as usize));
        v.extend(std::iter::repeat_n(EnemyKind::Brute, brutes as usize));
        v
    }

    fn max_alive(&self) -> usize {
        (6 + self.wave as usize).min(16)
    }

    /// Avance d'un pas. `spawns` : points d'apparition au sol.
    pub fn update(&mut self, world: &CollisionWorld, player: PlayerView, spawns: &[Vec3], dt: f32) -> Vec<HordeEvent> {
        let mut ev = Vec::new();

        // --- Vagues ---
        if self.countdown > 0.0 {
            let before = self.countdown.ceil();
            self.countdown -= dt;
            if self.countdown.ceil() < before && self.countdown > 0.0 {
                ev.push(HordeEvent::WaveIncoming);
            }
            if self.countdown <= 0.0 {
                self.countdown = 0.0;
                self.wave += 1;
                self.queue = Self::composition(self.wave);
                // Ordre mélangé
                for i in (1..self.queue.len()).rev() {
                    let j = self.rng.below(i as u32 + 1) as usize;
                    self.queue.swap(i, j);
                }
                self.spawn_timer = 0.0;
                ev.push(HordeEvent::WaveStarted(self.wave));
            }
        } else {
            self.spawn_timer -= dt;
            if self.spawn_timer <= 0.0 && !self.queue.is_empty() && self.enemies.len() < self.max_alive() {
                if let Some(kind) = self.queue.pop() {
                    let pos = self.pick_spawn(kind, spawns, player.feet);
                    self.enemies.push(Enemy::new(kind, pos, &mut self.rng));
                    ev.push(HordeEvent::Spawned(pos, kind));
                }
                self.spawn_timer = 0.75;
            }
            if self.queue.is_empty() && self.enemies.is_empty() && self.wave > 0 {
                ev.push(HordeEvent::WaveCleared(self.wave));
                self.countdown = BREAK_TIME;
            }
        }

        // --- Séparation : les ennemis ne s'empilent pas ---
        let n = self.enemies.len();
        let mut push = vec![Vec3::ZERO; n];
        for i in 0..n {
            for j in (i + 1)..n {
                let (a, b) = (&self.enemies[i], &self.enemies[j]);
                let mut d = a.pos - b.pos;
                if a.kind != EnemyKind::Eye {
                    d.y = 0.0;
                }
                let min = stats(a.kind).radius + stats(b.kind).radius + 0.3;
                let len = d.length();
                if len < min && len > 1e-4 {
                    let p = d / len * (min - len);
                    push[i] += p;
                    push[j] -= p;
                }
            }
        }

        // --- Ennemis ---
        for (i, e) in self.enemies.iter_mut().enumerate() {
            e.hurt = (e.hurt - dt).max(0.0);
            e.anim += dt;
            match e.kind {
                EnemyKind::Eye => update_eye(e, world, player, push[i], dt, &mut self.rng, &mut self.projectiles, &mut ev),
                _ => update_ground(e, world, player, push[i], dt, &mut self.rng, &mut ev),
            }
        }
        self.enemies.retain(|e| e.pos.y > -30.0);

        // --- Boules de feu ---
        let center = player.feet + Vec3::Y * 1.0;
        for p in &mut self.projectiles {
            let step = p.vel * dt;
            let ray = Ray::new(p.pos, step);
            if let Some(hit) = world.raycast(&ray, step.length()) {
                p.life = 0.0;
                ev.push(HordeEvent::Explosion(hit.point));
                continue;
            }
            p.pos += step;
            p.life -= dt;
            // Distance au segment du corps du joueur
            let seg_a = player.feet + Vec3::Y * 0.4;
            let seg_b = player.feet + Vec3::Y * 1.5;
            let t = ((p.pos - seg_a).dot(seg_b - seg_a) / (seg_b - seg_a).length_squared()).clamp(0.0, 1.0);
            if p.pos.distance(seg_a.lerp(seg_b, t)) < 0.75 {
                p.life = 0.0;
                ev.push(HordeEvent::PlayerHit { damage: stats(EnemyKind::Eye).damage, from: p.pos, knockback: Vec3::ZERO });
                ev.push(HordeEvent::Explosion(p.pos));
            }
        }
        self.projectiles.retain(|p| p.life > 0.0);

        // --- Soins ---
        for pk in &mut self.pickups {
            pk.life -= dt;
            if pk.pos.distance(center) < 1.5 {
                ev.push(HordeEvent::Healed(pk.pos, pk.heal));
                pk.life = 0.0;
            }
        }
        self.pickups.retain(|p| p.life > 0.0);
        ev
    }

    fn pick_spawn(&mut self, kind: EnemyKind, spawns: &[Vec3], player: Vec3) -> Vec3 {
        let far: Vec<Vec3> = spawns.iter().copied().filter(|s| s.distance(player) > 14.0).collect();
        let list = if far.is_empty() { spawns } else { &far };
        let base = if list.is_empty() {
            player + Vec3::new(20.0, 0.0, 0.0)
        } else {
            list[self.rng.below(list.len() as u32) as usize]
        };
        let jitter = Vec3::new(self.rng.range(-1.5, 1.5), 0.0, self.rng.range(-1.5, 1.5));
        match kind {
            EnemyKind::Eye => base + jitter + Vec3::Y * self.rng.range(6.0, 9.0),
            _ => base + jitter + Vec3::Y * 0.1,
        }
    }

    /// Fait apparaître un ennemi immédiatement (tests, captures).
    pub fn spawn_now(&mut self, kind: EnemyKind, pos: Vec3) {
        let mut e = Enemy::new(kind, pos, &mut self.rng);
        e.state = EnemyState::Chase;
        self.enemies.push(e);
    }

    /// Premier ennemi touché par un rayon : (index, distance, point).
    pub fn raycast(&self, ray: &Ray, max: f32) -> Option<(usize, f32, Vec3)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, e) in self.enemies.iter().enumerate() {
            for (c, r) in e.hit_spheres() {
                if let Some(t) = ray_sphere(ray, c, r) {
                    if t <= max && best.is_none_or(|(_, b)| t < b) {
                        best = Some((i, t));
                    }
                }
            }
        }
        best.map(|(i, t)| (i, t, ray.at(t)))
    }

    /// Inflige des dégâts. Renvoie la mort éventuelle (l'ennemi est retiré).
    pub fn damage(&mut self, index: usize, amount: f32) -> Option<Kill> {
        let e = self.enemies.get_mut(index)?;
        e.hp -= amount;
        e.hurt = 0.12;
        if e.hp > 0.0 {
            return None;
        }
        let e = self.enemies.remove(index);
        let score = stats(e.kind).score * self.wave.max(1);
        self.kills += 1;
        self.score += score;
        // Les ennemis lâchent parfois une âme qui soigne.
        let chance = match e.kind {
            EnemyKind::Brute => 1.0,
            EnemyKind::Eye => 0.3,
            EnemyKind::Ghoul => 0.18,
        };
        if self.rng.chance(chance) {
            let heal = if e.kind == EnemyKind::Brute { 35.0 } else { 20.0 };
            self.pickups.push(Pickup { pos: e.center(), life: 25.0, heal });
        }
        Some(Kill { pos: e.center(), kind: e.kind, score })
    }
}

fn update_ground(
    e: &mut Enemy,
    world: &CollisionWorld,
    player: PlayerView,
    push: Vec3,
    dt: f32,
    rng: &mut Rng,
    ev: &mut Vec<HordeEvent>,
) {
    let st = stats(e.kind);
    let mut to = player.feet - e.body.position;
    let dy = to.y;
    to.y = 0.0;
    let dist = to.length();
    let dir = if dist > 1e-3 { to / dist } else { Vec3::ZERO };
    let mut wish = Vec3::ZERO;
    let mut jump = false;

    match e.state {
        EnemyState::Spawning(t) => {
            let t = t - dt;
            e.state = if t <= 0.0 { EnemyState::Chase } else { EnemyState::Spawning(t) };
        }
        EnemyState::Chase => {
            wish = dir;
            if e.detour > 0.0 {
                e.detour -= dt;
                wish = Quat::from_rotation_y(e.detour_dir * 1.2) * dir;
            }
            if dist < st.engage && dy.abs() < 2.5 {
                e.state = EnemyState::Windup(st.windup);
                ev.push(HordeEvent::Windup(e.center(), e.kind));
            }
            // Coincé contre un obstacle ? On saute et on contourne.
            if e.body.horizontal_speed() < 1.2 && dist > st.engage {
                e.stuck += dt;
                if e.stuck > 0.35 {
                    jump = true;
                    e.stuck = 0.0;
                    e.detour = 0.9;
                    e.detour_dir = if rng.chance(0.5) { 1.0 } else { -1.0 };
                }
            } else {
                e.stuck = (e.stuck - dt).max(0.0);
            }
        }
        EnemyState::Windup(t) => {
            let t = t - dt;
            if t <= 0.0 {
                if dist < st.reach && dy.abs() < 2.5 {
                    let knockback = if e.kind == EnemyKind::Brute { dir * 9.0 + Vec3::Y * 5.0 } else { dir * 3.0 };
                    ev.push(HordeEvent::PlayerHit { damage: st.damage, from: e.center(), knockback });
                }
                e.state = EnemyState::Recover(st.recover);
            } else {
                e.state = EnemyState::Windup(t);
            }
        }
        EnemyState::Recover(t) => {
            let t = t - dt;
            wish = dir * 0.3;
            e.state = if t <= 0.0 { EnemyState::Chase } else { EnemyState::Recover(t) };
        }
    }

    if !matches!(e.state, EnemyState::Spawning(_)) {
        let input = MoveInput { wish_dir: (wish + push * 2.0).normalize_or_zero(), sprint: false, jump, crouch: false };
        e.body.update(world, input, dt);
    }
    e.pos = e.body.position;
    e.vel = e.body.velocity;
    if dir != Vec3::ZERO {
        let target = (-dir.x).atan2(-dir.z);
        e.facing = lerp_angle(e.facing, target, (dt * 10.0).min(1.0));
    }
}

#[allow(clippy::too_many_arguments)]
fn update_eye(
    e: &mut Enemy,
    world: &CollisionWorld,
    player: PlayerView,
    push: Vec3,
    dt: f32,
    rng: &mut Rng,
    projectiles: &mut Vec<Projectile>,
    ev: &mut Vec<HordeEvent>,
) {
    if let EnemyState::Spawning(t) = e.state {
        let t = t - dt;
        e.state = if t <= 0.0 { EnemyState::Chase } else { EnemyState::Spawning(t) };
        return;
    }
    // Tourne autour du joueur, à distance et en hauteur.
    let mut away = e.pos - player.eye;
    away.y = 0.0;
    let away = if away.length() > 0.1 { away.normalize() } else { Vec3::X };
    let around = Quat::from_rotation_y(e.orbit * 0.5) * away;
    let desired = player.eye + around * 12.0 + Vec3::Y * (4.5 + (e.anim * 0.7).sin());
    let steer = (desired - e.pos).clamp_length_max(1.0) * 14.0 - e.vel * 1.5 + push * 6.0;
    e.vel = (e.vel + steer * dt).clamp_length_max(stats(EnemyKind::Eye).speed);
    // Évite les murs et le sol
    let speed = e.vel.length();
    if speed > 0.1 {
        if let Some(hit) = world.raycast(&Ray::new(e.pos, e.vel), speed * dt + 0.9) {
            e.vel -= hit.normal * e.vel.dot(hit.normal);
            e.vel += hit.normal * 2.0;
        }
    }
    if world.raycast(&Ray::new(e.pos, Vec3::NEG_Y), 2.5).is_some() {
        e.vel.y += 12.0 * dt;
    }
    e.pos += e.vel * dt;
    let look = player.eye - e.pos;
    e.facing = (-look.x).atan2(-look.z);

    // Tir
    let dist = look.length();
    match e.state {
        EnemyState::Windup(t) => {
            let t = t - dt;
            if t <= 0.0 {
                let lead = player.velocity * (dist / FIREBALL_SPEED) * 0.6;
                let aim = (player.eye - Vec3::Y * 0.3 + lead - e.pos).normalize_or_zero();
                projectiles.push(Projectile { pos: e.pos + aim * 0.8, vel: aim * FIREBALL_SPEED, life: 6.0 });
                ev.push(HordeEvent::Shot(e.pos));
                e.fire_timer = rng.range(2.2, 3.2);
                e.state = EnemyState::Chase;
            } else {
                e.state = EnemyState::Windup(t);
            }
        }
        _ => {
            e.fire_timer -= dt;
            let visible = world.raycast(&Ray::new(e.pos, look), dist).is_none();
            if e.fire_timer <= 0.0 && dist < 32.0 && visible {
                e.state = EnemyState::Windup(stats(EnemyKind::Eye).windup);
                ev.push(HordeEvent::Windup(e.pos, e.kind));
            }
        }
    }
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let mut d = (b - a) % TAU;
    if d > std::f32::consts::PI {
        d -= TAU;
    } else if d < -std::f32::consts::PI {
        d += TAU;
    }
    a + d * t
}

/// Intersection rayon / sphère (distance d'entrée).
pub fn ray_sphere(ray: &Ray, center: Vec3, radius: f32) -> Option<f32> {
    let oc = ray.origin - center;
    let b = oc.dot(ray.direction);
    let c = oc.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let t = if -b - s > 0.0 { -b - s } else { -b + s };
    (t > 0.0).then_some(t)
}

/// Meilleurs résultats de la Horde (`horde.cfg`).
#[derive(Clone, Copy, Debug, Default)]
pub struct HordeRecords {
    pub best_wave: u32,
    pub best_score: u32,
    pub best_kills: u32,
}

impl HordeRecords {
    fn path() -> std::path::PathBuf {
        crate::data_dir().join("horde.cfg")
    }

    pub fn load() -> Self {
        let mut r = Self::default();
        let Ok(text) = std::fs::read_to_string(Self::path()) else { return r };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v: u32 = v.trim().parse().unwrap_or(0);
            match k.trim() {
                "best_wave" => r.best_wave = v,
                "best_score" => r.best_score = v,
                "best_kills" => r.best_kills = v,
                _ => {}
            }
        }
        r
    }

    /// Met à jour les records ; renvoie `true` si un record est battu.
    pub fn submit(&mut self, wave: u32, score: u32, kills: u32) -> bool {
        let better = wave > self.best_wave || score > self.best_score;
        self.best_wave = self.best_wave.max(wave);
        self.best_score = self.best_score.max(score);
        self.best_kills = self.best_kills.max(kills);
        better
    }

    pub fn save(&self) {
        let text = format!(
            "# Records du mode Horde\nbest_wave={}\nbest_score={}\nbest_kills={}\n",
            self.best_wave, self.best_score, self.best_kills
        );
        if let Err(e) = std::fs::write(Self::path(), text) {
            log::warn!("Impossible d'enregistrer les records de la Horde : {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena() -> CollisionWorld {
        let mut w = CollisionWorld::new();
        w.add_mesh(&MeshData::plane(vec2(200.0, 200.0), Color::WHITE), Mat4::IDENTITY, 0);
        w
    }

    fn view(at: Vec3) -> PlayerView {
        PlayerView { feet: at, eye: at + Vec3::Y * 1.65, velocity: Vec3::ZERO }
    }

    #[test]
    fn les_vagues_grossissent() {
        assert!(Horde::composition(1).len() < Horde::composition(5).len());
        assert!(Horde::composition(1).iter().all(|k| *k == EnemyKind::Ghoul));
        assert!(Horde::composition(4).contains(&EnemyKind::Brute));
        assert!(Horde::composition(4).contains(&EnemyKind::Eye));
    }

    #[test]
    fn un_rampant_vient_frapper_le_joueur() {
        let w = arena();
        let mut h = Horde::new(1);
        let spawns = [vec3(20.0, 0.1, 0.0)];
        let mut hit = false;
        let mut started = false;
        for _ in 0..(20.0 * 60.0) as usize {
            for e in h.update(&w, view(Vec3::ZERO), &spawns, 1.0 / 60.0) {
                match e {
                    HordeEvent::WaveStarted(1) => started = true,
                    HordeEvent::PlayerHit { damage, .. } => {
                        assert!(damage > 0.0);
                        hit = true;
                    }
                    _ => {}
                }
            }
            if hit {
                break;
            }
        }
        assert!(started, "la première vague aurait dû commencer");
        assert!(hit, "un rampant aurait dû atteindre le joueur");
    }

    #[test]
    fn tuer_toute_la_vague_lance_la_pause() {
        let w = arena();
        let mut h = Horde::new(2);
        let spawns = [vec3(15.0, 0.1, 0.0), vec3(-15.0, 0.1, 0.0)];
        let mut cleared = false;
        for _ in 0..(40.0 * 60.0) as usize {
            for e in h.update(&w, view(vec3(0.0, 0.0, 30.0)), &spawns, 1.0 / 60.0) {
                if let HordeEvent::WaveCleared(1) = e {
                    cleared = true;
                }
            }
            // Le « joueur » abat tout ce qui apparaît.
            while !h.enemies.is_empty() {
                let hp = h.enemies[0].hp;
                assert!(h.damage(0, hp + 1.0).is_some());
            }
            if cleared {
                break;
            }
        }
        assert!(cleared);
        assert_eq!(h.kills as usize, Horde::composition(1).len());
        assert!(h.countdown > 0.0);
    }

    #[test]
    fn le_tir_touche_le_bon_ennemi() {
        let mut h = Horde::new(3);
        let mut rng = Rng::new(1);
        h.enemies.push(Enemy::new(EnemyKind::Ghoul, vec3(0.0, 0.0, -10.0), &mut rng));
        h.enemies.push(Enemy::new(EnemyKind::Ghoul, vec3(0.0, 0.0, -5.0), &mut rng));
        let ray = Ray::new(vec3(0.0, 1.0, 0.0), Vec3::NEG_Z);
        let (i, t, _) = h.raycast(&ray, 100.0).unwrap();
        assert_eq!(i, 1, "le plus proche d'abord");
        assert!((t - 4.58).abs() < 0.1, "distance {t}");
        assert!(h.raycast(&Ray::new(vec3(0.0, 1.0, 0.0), Vec3::Z), 100.0).is_none());
    }

    #[test]
    fn records_de_la_horde() {
        let mut r = HordeRecords::default();
        assert!(r.submit(3, 1200, 10));
        assert!(!r.submit(2, 500, 4));
        assert!(r.submit(3, 1500, 9));
        assert_eq!((r.best_wave, r.best_score, r.best_kills), (3, 1500, 10));
    }
}
