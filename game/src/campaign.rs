//! Les Stations : une suite de parcours chronométrés de plus en plus durs.
//!
//! Un parcours se décrit section par section dans un repère local (x à droite, y en haut,
//! z vers l'avant) dont l'origine est le dernier checkpoint. Chaque section est prouvée
//! faisable par un bot (`solver.rs`).

use std::f32::consts::{FRAC_PI_2, TAU};

use fastfps_engine::noise::Rng;
use fastfps_engine::prelude::*;

use crate::assets::{self, ModelId};
use crate::challenge;
use crate::level::{Builder, JumpPad, Level, Mood, TAG_PROP};
use crate::models::{self, pal};
use crate::speedrun::{Medal, Records};
use crate::traps::{Blade, Shuttle, Traps};

/// Fiche d'un parcours.
pub struct Station {
    pub name: &'static str,
    pub theme: &'static str,
    /// De 1 à 6.
    pub difficulty: u32,
    /// Fichier des records.
    pub file: &'static str,
    /// Temps à battre : bronze, argent, or, éclipse.
    pub medals: [f32; 4],
    build: fn(Course) -> Level,
}

pub const STATIONS: [Station; 6] = [
    Station {
        name: "Le Calvaire",
        theme: "Toutes les mecaniques, une par une",
        difficulty: 1,
        file: "",
        medals: [180.0, 110.0, 75.0, 55.0],
        build: |c| challenge::build(c.b.ctx, c.b.world),
    },
    Station {
        name: "La Gorge",
        theme: "Wall runs et wall jumps, jamais au sol",
        difficulty: 3,
        file: "records_station_2.cfg",
        medals: [150.0, 85.0, 50.0, 32.0],
        build: gorge,
    },
    Station {
        name: "Les Ames",
        theme: "Les ames rechargent dash, flash et double saut",
        difficulty: 4,
        file: "records_station_3.cfg",
        medals: [150.0, 80.0, 46.0, 28.0],
        build: souls,
    },
    Station {
        name: "L'Horloge",
        theme: "Plateformes mobiles, dalles fragiles et lames",
        difficulty: 4,
        file: "records_station_4.cfg",
        medals: [170.0, 100.0, 62.0, 42.0],
        build: clockwork,
    },
    Station {
        name: "L'Abime",
        theme: "Glisse, saute, ne freine jamais",
        difficulty: 5,
        file: "records_station_5.cfg",
        medals: [160.0, 95.0, 60.0, 40.0],
        build: abyss,
    },
    Station {
        name: "L'Ascension",
        theme: "L'epreuve finale : tout, vers le haut",
        difficulty: 6,
        file: "records_station_6.cfg",
        medals: [200.0, 115.0, 72.0, 46.0],
        build: ascension,
    },
];

impl Station {
    pub fn build(&self, ctx: Option<&mut Context>, world: &mut CollisionWorld) -> Level {
        (self.build)(Course::new(ctx, world))
    }

    pub fn records(&self) -> Records {
        Records::load_file(self.file)
    }

    /// Première médaille plus dure que `medal`, avec son temps.
    pub fn next_medal(&self, medal: Option<Medal>) -> Option<(Medal, f32)> {
        let i = medal.map_or(0, |m| m as usize + 1);
        Medal::ALL.get(i).map(|&m| (m, self.medals[i]))
    }

    pub fn medal(&self, time: f32) -> Option<Medal> {
        Medal::ALL.into_iter().rev().find(|m| time <= self.medals[*m as usize])
    }
}

/// Constructeur de parcours.
pub struct Course<'a, 'b> {
    b: Builder<'a, 'b>,
    /// Repère local de la section.
    frame: Mat4,
    turns: i32,
    checkpoints: Vec<(Vec3, Vec3)>,
    targets: Vec<Vec3>,
    hints: Vec<(Vec3, f32, &'static str)>,
    pads: Vec<JumpPad>,
    gates: Vec<usize>,
    traps: Traps,
    route: Vec<Vec<Vec3>>,
    brazier: MeshId,
    pad: (MeshId, MeshId),
    /// Boîtes des objets solides : le décor lointain les évite.
    boxes: Vec<Aabb>,
}

impl<'a, 'b> Course<'a, 'b> {
    pub fn new(ctx: Option<&'a mut Context<'b>>, world: &'a mut CollisionWorld) -> Self {
        let mut b = Builder { ctx, world, props: Vec::new() };
        let brazier = b.mesh(&assets::load(ModelId::Brazier).body);
        let pad = assets::load(ModelId::Pad);
        let pad = (b.mesh(&pad.body), b.mesh(&pad.glow));
        Self {
            b,
            frame: Mat4::IDENTITY,
            turns: 0,
            checkpoints: Vec::new(),
            targets: Vec::new(),
            hints: Vec::new(),
            pads: Vec::new(),
            gates: Vec::new(),
            traps: Traps::default(),
            route: vec![Vec::new()],
            brazier,
            pad,
            boxes: Vec::new(),
        }
    }

    // ---- Repère ----------------------------------------------------------------

    /// Point local (x à droite, y en haut, z devant) → monde.
    fn at(&self, p: Vec3) -> Vec3 {
        self.frame.transform_point3(vec3(p.x, p.y, -p.z))
    }

    fn dir(&self, d: Vec3) -> Vec3 {
        self.frame.transform_vector3(vec3(d.x, d.y, -d.z))
    }

    /// Dimensions locales → monde (les virages sont à angle droit).
    fn extent(&self, size: Vec3) -> Vec3 {
        self.dir(size).abs()
    }

    /// Déplace l'origine, puis tourne d'un quart de tour (`1` = à droite, `-1` = à gauche).
    fn advance(&mut self, p: Vec3, turn: i32) {
        self.turns += turn;
        let rot = Quat::from_rotation_y(-self.turns as f32 * FRAC_PI_2);
        self.frame = Mat4::from_rotation_translation(rot, self.at(p));
    }

    // ---- Décor solide ------------------------------------------------------------

    /// Pavé entre deux coins locaux.
    fn block(&mut self, a: Vec3, b: Vec3, color: u32) {
        let (a, b) = (self.at(a), self.at(b));
        let (min, max) = (a.min(b), a.max(b));
        let data = MeshData::cuboid(max - min, Color::hex(color));
        self.b.solid_new(&data, Mat4::from_translation((min + max) * 0.5));
        self.boxes.push(Aabb::new(min, max));
    }

    /// Plateforme dont le dessus est à `top`, avec un liseré clair au bord.
    pub fn plat(&mut self, x: (f32, f32), z: (f32, f32), top: f32, thick: f32) {
        self.block(vec3(x.0, top - thick, z.0), vec3(x.1, top, z.1), pal::STONE);
        let (a, b) = (self.at(vec3(x.0 + 0.15, top, z.0 + 0.15)), self.at(vec3(x.1 - 0.15, top + 0.03, z.1 - 0.15)));
        let data = MeshData::cuboid((b - a).abs(), Color::hex(pal::STONE_LIGHT));
        self.b.solid_new(&data, Mat4::from_translation((a + b) * 0.5));
    }

    /// Mur de wall run le long du chemin : `x` = face côté joueur, vers l'extérieur si `side` > 0.
    fn wall(&mut self, x: f32, side: f32, z: (f32, f32), y: (f32, f32)) {
        self.block(vec3(x, y.0, z.0), vec3(x + side, y.1, z.1), pal::STONE_DARK);
        // Deux lignes de runes : la hauteur idéale pour courir
        for h in [0.35, 0.65] {
            let h = y.0 + (y.1 - y.0) * h;
            self.rune(vec3(x - side.signum() * 0.02, h, (z.0 + z.1) * 0.5), vec3(0.05, 0.14, (z.1 - z.0).abs()));
        }
    }

    /// Mur en travers du chemin (face côté joueur en `z`).
    fn cross_wall(&mut self, x: (f32, f32), z: f32, y: (f32, f32), thick: f32) {
        self.block(vec3(x.0, y.0, z), vec3(x.1, y.1, z + thick), pal::STONE_DARK);
        for h in [0.35, 0.65] {
            let h = y.0 + (y.1 - y.0) * h;
            self.rune(vec3((x.0 + x.1) * 0.5, h, z - 0.02), vec3((x.1 - x.0).abs(), 0.14, 0.05));
        }
    }

    /// Trait lumineux.
    fn rune(&mut self, center: Vec3, size: Vec3) {
        let mesh = self.b.mesh(&MeshData::cuboid(self.extent(size), Color::hex(pal::RUNE)));
        let at = Mat4::from_translation(self.at(center));
        self.b.decor(mesh, at, 0.95, 0);
    }

    /// Pente descendante de `z.0` (hauteur `y.0`) à `z.1` (hauteur `y.1`).
    fn slope(&mut self, x: (f32, f32), z: (f32, f32), y: (f32, f32)) {
        let (w, h, l) = (x.1 - x.0, y.0 - y.1, z.1 - z.0);
        let data = MeshData::ramp(vec3(w, h, l), Color::hex(pal::STONE));
        let rot = Quat::from_rotation_y(std::f32::consts::PI - self.turns as f32 * FRAC_PI_2);
        let center = self.at(vec3((x.0 + x.1) * 0.5, (y.0 + y.1) * 0.5, (z.0 + z.1) * 0.5));
        self.b.solid_new(&data, Mat4::from_rotation_translation(rot, center));
        // Socle sous la pente
        self.block(vec3(x.0, y.1 - 1.5, z.0), vec3(x.1, y.1, z.1), pal::STONE_DARK);
    }

    // ---- Mécanismes --------------------------------------------------------------

    pub fn mover(&mut self, a: Vec3, b: Vec3, size: Vec3, period: f32, phase: f32) {
        let half = Vec3::Y * size.y * 0.5;
        let path = Shuttle { a: self.at(a) - half, b: self.at(b) - half, period, phase };
        let size = self.extent(size);
        self.traps.add_mover(self.b.world, path, size);
    }

    /// Dalle fragile carrée, dessus en `y`.
    pub fn crumble(&mut self, x: f32, y: f32, z: f32, size: f32) {
        let center = self.at(vec3(x, y - 0.25, z));
        self.traps.add_crumble(self.b.world, center, vec3(size, 0.5, size));
    }

    pub fn soul(&mut self, x: f32, y: f32, z: f32) {
        let at = self.at(vec3(x, y, z));
        self.traps.souls.push(at);
    }

    /// Lame en travers du chemin (elle tourne face au joueur).
    pub fn blade(&mut self, a: Vec3, b: Vec3, radius: f32, period: f32, phase: f32) {
        let path = Shuttle { a: self.at(a), b: self.at(b), period, phase };
        let axis = self.dir(Vec3::Z);
        self.traps.blades.push(Blade { path, radius, axis });
    }

    fn jump_pad(&mut self, x: f32, y: f32, z: f32, launch: Vec3) {
        let at = self.at(vec3(x, y, z));
        self.b.world.add_mesh(&MeshData::cylinder(1.4, 0.2, 10, Color::WHITE), Mat4::from_translation(at), TAG_PROP);
        self.b.decor(self.pad.0, Mat4::from_translation(at), 0.0, 0);
        let launch = self.dir(launch);
        self.pads.push(JumpPad { position: at + Vec3::Y * 0.25, radius: 1.3, launch });
    }

    fn target(&mut self, x: f32, y: f32, z: f32) {
        let at = self.at(vec3(x, y, z));
        self.targets.push(at);
    }

    fn hint(&mut self, text: &'static str) {
        let at = self.at(Vec3::ZERO);
        self.hints.push((at, 6.0, text));
    }

    /// Point de passage, pour les bots et le guide lumineux.
    fn way(&mut self, x: f32, y: f32, z: f32) {
        let at = self.at(vec3(x, y, z));
        if let Some(section) = self.route.last_mut() {
            section.push(at);
        }
    }

    /// Plateforme de repos avec un checkpoint. Elle devient l'origine de la section suivante.
    fn rest(&mut self, x: f32, y: f32, z: f32, turn: i32) {
        self.advance(vec3(x, y, z), turn);
        self.plat((-3.5, 3.5), (-3.0, 3.0), 0.0, 1.6);
        // Pilier qui se perd dans la brume
        self.block(vec3(-1.6, -26.0, -1.4), vec3(1.6, -1.6, 1.4), pal::STONE_DARK);
        self.checkpoint();
    }

    fn checkpoint(&mut self) {
        let spawn = self.at(vec3(0.0, 0.05, 0.0));
        let base = self.at(vec3(2.7, 0.0, -2.2));
        self.b.world.add_mesh(&MeshData::cylinder(0.5, 1.9, 6, Color::WHITE), Mat4::from_translation(base), TAG_PROP);
        self.b.decor(self.brazier, Mat4::from_translation(base), 0.0, 0);
        if !self.checkpoints.is_empty() {
            if let Some(section) = self.route.last_mut() {
                section.push(spawn);
            }
            self.route.push(Vec::new());
        }
        self.gates.push(self.targets.len());
        self.checkpoints.push((spawn, base + Vec3::Y * 1.75));
    }

    /// Décor lointain (mer, aiguilles, épées), puis assemblage du niveau.
    pub fn finish(mut self, mood: Mood) -> Level {
        let bounds = self.boxes.iter().fold(Aabb::EMPTY, |a, b| a.union(b));
        let kill_y = if self.checkpoints.is_empty() {
            -20.0
        } else {
            // Le point de repos le plus bas fixe l'altitude du vide.
            self.checkpoints.iter().map(|c| c.0.y).fold(f32::INFINITY, f32::min) - 22.0
        };
        let sea_y = kill_y - 7.0;
        let mut rng = Rng::new(666 + self.targets.len() as u64 * 7 + self.boxes.len() as u64);
        let b = &mut self.b;
        if !self.boxes.is_empty() {
            let center = bounds.center();
            let sea = b.mesh(&MeshData::plane(vec2(1400.0, 1400.0), Color::hex(pal::LAVA)));
            b.decor(sea, Mat4::from_translation(vec3(center.x, sea_y, center.z)), 1.0, 0);
            if let Some(p) = b.props.last_mut() {
                p.tint = mood.sea();
            }
            let crusts: Vec<MeshId> = (0..3).map(|i| b.mesh(&models::lava_crust(3.0 + i as f32))).collect();
            let spires: Vec<MeshId> = (0..3).map(|i| b.mesh(&models::spire(80 + i))).collect();
            let sword = b.mesh(&assets::load(ModelId::Sword).body);
            let size = bounds.max - bounds.min;
            let mut spot = |clear: f32, reach: f32| {
                // Au large du parcours : jamais sur le chemin
                for _ in 0..40 {
                    let p = vec3(
                        center.x + rng.range(-0.5, 0.5) * (size.x + reach * 2.0),
                        sea_y,
                        center.z + rng.range(-0.5, 0.5) * (size.z + reach * 2.0),
                    );
                    let near = self.boxes.iter().any(|b| {
                        let q = p.clamp(vec3(b.min.x, p.y, b.min.z), vec3(b.max.x, p.y, b.max.z));
                        q.distance(p) < clear
                    });
                    if !near {
                        return Some((p, [rng.next_f32(), rng.next_f32(), rng.next_f32(), rng.next_f32()]));
                    }
                }
                None
            };
            for i in 0..60 {
                let Some((p, r)) = spot(6.0, 110.0) else { continue };
                let t = Mat4::from_scale_rotation_translation(
                    Vec3::splat(0.6 + r[0] * 2.0),
                    Quat::from_rotation_y(r[1] * TAU),
                    p + Vec3::Y * 0.05,
                );
                b.decor(crusts[i % 3], t, 0.0, 1);
            }
            let rise = (bounds.max.y - sea_y).max(30.0);
            for i in 0..55 {
                let Some((p, r)) = spot(22.0, 90.0) else { continue };
                let rot = Quat::from_euler(EulerRot::YXZ, r[0] * TAU, r[1] * 0.24 - 0.12, r[2] * 0.24 - 0.12);
                let scale = vec3(3.0 + r[3] * 5.0, rise * (0.5 + r[1] * 0.8), 3.0 + r[3] * 5.0);
                b.decor(spires[i % 3], Mat4::from_scale_rotation_translation(scale, rot, p - Vec3::Y * 2.0), 0.0, 0);
            }
            for _ in 0..4 {
                let Some((p, r)) = spot(28.0, 60.0) else { continue };
                let rot = Quat::from_rotation_y(r[0] * TAU) * Quat::from_rotation_z(r[1] * 0.4 - 0.2);
                b.decor(sword, Mat4::from_scale_rotation_translation(Vec3::splat(1.8), rot, p - Vec3::Y * 4.0), 0.0, 0);
            }
        }
        let flame_mesh = b.mesh(&models::flame());
        let spawn = self.checkpoints.first().map_or(Vec3::Y * 0.05, |c| c.0);
        Level {
            mood,
            traps: self.traps,
            gates: self.gates,
            route: self.route,
            props: self.b.props,
            checkpoints: self.checkpoints,
            kill_y,
            spawn_yaw: 0.0,
            hints: self.hints,
            target_bob: 0.12,
            kill_boxes: Vec::new(),
            spawn_points: Vec::new(),
            pads: self.pads,
            pad_glow: self.pad.1,
            braziers: Vec::new(),
            flame_mesh,
            lava: Vec::new(),
            spawn,
            target_spots: self.targets,
        }
    }
}

// =============================================================================
// 2. La Gorge : wall runs et wall jumps
// =============================================================================

fn gorge(mut c: Course) -> Level {
    c.rest(0.0, 0.0, 0.0, 0);
    c.hint("Le sol n'existe plus : cours sur le mur, et saute avant de glisser.");
    // Un long mur
    c.wall(2.6, 1.0, (5.0, 38.0), (-5.0, 7.0));
    c.way(1.8, 1.5, 9.0);
    c.way(1.8, 1.0, 24.0);
    c.target(-6.0, 3.0, 18.0);
    c.rest(0.0, 0.0, 51.0, 0);

    // Trois murs alternés
    c.hint("Change de mur en sautant : le wall jump recharge le double saut.");
    c.wall(-2.8, -1.0, (5.0, 18.0), (-5.0, 7.0));
    c.wall(2.8, 1.0, (18.0, 32.0), (-5.0, 8.0));
    c.wall(-2.8, -1.0, (32.0, 46.0), (-5.0, 9.0));
    c.way(-2.0, 1.5, 9.0);
    c.way(2.0, 2.0, 22.0);
    c.way(-2.0, 2.5, 36.0);
    c.target(0.0, 9.5, 25.0);
    c.rest(0.0, 1.0, 54.0, 0);

    // Cheminée suspendue au-dessus du vide
    c.hint("Cheminee sans fond : rebondis d'un mur a l'autre jusqu'en haut.");
    c.wall(-2.1, -1.0, (4.0, 10.0), (-6.0, 13.0));
    c.wall(2.1, 1.0, (4.0, 10.0), (-6.0, 13.0));
    for y in [2.0, 4.0, 6.0, 8.0, 10.0] {
        c.way(0.0, y, 7.0);
    }
    c.target(0.0, 15.0, 14.0);
    c.rest(0.0, 11.0, 13.0, 0);

    // Virage : d'un mur à celui d'en face, à angle droit
    c.hint("Virage serre : jette-toi du mur de droite vers celui d'en face.");
    c.wall(2.8, 1.0, (5.0, 20.0), (-6.0, 7.0));
    c.cross_wall((-32.0, 0.5), 24.0, (-6.0, 7.0), 1.0);
    c.way(2.0, 1.5, 9.0);
    c.way(1.5, 1.5, 18.0);
    c.way(-4.0, 1.5, 22.8);
    c.way(-22.0, 1.0, 22.8);
    c.target(4.0, 4.0, 28.0);
    c.rest(-43.0, 0.0, 22.0, -1);

    // Le défilé des lames
    c.hint("Chaque mur a sa lame. Observe le rythme, puis ne t'arrete plus.");
    c.wall(2.8, 1.0, (5.0, 19.0), (-6.0, 8.0));
    c.wall(-2.8, -1.0, (19.0, 33.0), (-6.0, 9.0));
    c.wall(2.8, 1.0, (33.0, 47.0), (-6.0, 10.0));
    c.wall(-2.8, -1.0, (47.0, 61.0), (-6.0, 11.0));
    c.blade(vec3(2.0, -1.5, 13.0), vec3(2.0, 5.5, 13.0), 1.5, 2.6, 0.0);
    c.blade(vec3(-2.0, 6.0, 27.0), vec3(-2.0, -1.0, 27.0), 1.5, 2.6, 0.25);
    c.blade(vec3(2.0, -1.0, 41.0), vec3(2.0, 6.5, 41.0), 1.5, 2.4, 0.5);
    c.blade(vec3(-2.0, 7.0, 55.0), vec3(-2.0, -0.5, 55.0), 1.5, 2.4, 0.75);
    c.way(2.0, 1.5, 9.0);
    c.way(-2.0, 2.0, 23.0);
    c.way(2.0, 2.0, 37.0);
    c.way(-2.0, 2.0, 51.0);
    c.target(0.0, 7.0, 40.0);
    c.rest(0.0, 0.0, 69.0, 0);
    c.target(0.0, 5.0, 14.0);
    c.finish(Mood::Ash)
}

// =============================================================================
// 3. Les Âmes : tout en l'air
// =============================================================================

fn souls(mut c: Course) -> Level {
    c.rest(0.0, 0.0, 0.0, 0);
    c.hint("Une ame rend le dash ({dash}), le flash ({flash}) et le double saut. Vise-la !");
    c.soul(0.0, 1.6, 22.0);
    c.way(0.0, 1.0, 22.0);
    c.target(6.0, 4.0, 24.0);
    c.rest(0.0, 0.0, 49.0, 0);

    // Plus loin et plus haut
    c.hint("Deux ames, un seul elan : depense tout avant de toucher la suivante.");
    c.soul(0.0, 2.0, 17.0);
    c.soul(0.0, 2.6, 33.0);
    c.way(0.0, 1.2, 17.0);
    c.way(0.0, 1.8, 33.0);
    c.target(-7.0, 5.0, 26.0);
    c.rest(0.0, 1.5, 50.0, 0);

    // Virage en plein vol
    c.hint("Le double saut change ta direction : tourne en plein vol.");
    c.soul(0.0, 1.8, 16.0);
    c.soul(-4.0, 2.2, 30.0);
    c.soul(-19.0, 2.4, 32.0);
    c.way(0.0, 1.0, 16.0);
    c.way(-4.0, 1.4, 30.0);
    c.way(-19.0, 1.6, 32.0);
    c.target(4.0, 5.0, 36.0);
    c.rest(-36.0, 0.5, 32.0, -1);

    // Murs pleins : le flash est la seule porte
    c.hint("Un mur en plein vide. Flash ({flash}) au travers, l'ame de l'autre cote te le rend.");
    c.cross_wall((-14.0, 14.0), 11.0, (-14.0, 16.0), 1.0);
    c.soul(0.0, 1.6, 18.0);
    c.cross_wall((-14.0, 14.0), 26.0, (-14.0, 16.0), 1.0);
    c.soul(0.0, 1.8, 33.0);
    c.way(0.0, 1.0, 7.5);
    c.way(0.0, 1.0, 18.0);
    c.way(0.0, 1.0, 22.5);
    c.way(0.0, 1.0, 33.0);
    c.target(5.0, 3.0, 19.0);
    c.rest(0.0, 0.0, 47.0, 0);

    // La grande traversée
    c.hint("La grande traversee : quatre ames, trois lames, aucun repos.");
    for (i, (x, y)) in [(0.0, 1.8), (4.0, 2.4), (-3.0, 3.0), (1.0, 3.4)].into_iter().enumerate() {
        let z = 16.0 + i as f32 * 15.5;
        c.soul(x, y, z);
        c.way(x, y - 0.8, z);
    }
    c.blade(vec3(-4.0, 1.8, 24.0), vec3(8.0, 1.8, 24.0), 1.7, 3.0, 0.0);
    c.blade(vec3(6.0, 2.4, 39.0), vec3(-6.0, 2.4, 39.0), 1.7, 3.0, 0.3);
    c.blade(vec3(-6.0, 3.0, 55.0), vec3(5.0, 3.0, 55.0), 1.7, 2.6, 0.6);
    c.target(-8.0, 6.0, 40.0);
    c.rest(0.0, 2.0, 80.0, 0);
    c.target(0.0, 5.0, 14.0);
    c.finish(Mood::Souls)
}

// =============================================================================
// 4. L'Horloge : rythme
// =============================================================================

fn clockwork(mut c: Course) -> Level {
    let plate = vec3(3.6, 0.5, 3.6);
    c.rest(0.0, 0.0, 0.0, 0);
    c.hint("Attends la plateforme, ou va la chercher. Sauter garde son elan.");
    c.mover(vec3(0.0, 0.0, 7.0), vec3(0.0, 0.0, 33.0), plate, 6.0, 0.0);
    c.way(0.0, 0.0, 9.0);
    c.way(0.0, 0.0, 32.0);
    c.target(-6.0, 3.0, 16.0);
    c.rest(0.0, 0.0, 45.0, 0);

    // Dalles qui s'effondrent, en zigzag
    c.hint("Ces dalles ne tiennent qu'une demi-seconde. Ne t'arrete surtout pas.");
    for (i, x) in [0.0, 2.5, -1.5, -4.5, -1.0, 3.0, 0.5, 0.0].into_iter().enumerate() {
        let z = 8.5 + i as f32 * 6.4;
        c.crumble(x, (i as f32 * 0.35).min(2.0), z, 2.4);
        c.way(x, (i as f32 * 0.35).min(2.0), z);
    }
    c.target(7.0, 5.0, 30.0);
    c.rest(0.0, 2.0, 62.0, 0);

    // Ascenseur sous les lames
    c.hint("L'ascenseur traverse les lames : esquive en vol, puis reprends-le.");
    c.mover(vec3(0.0, -0.5, 7.0), vec3(0.0, 12.0, 7.0), vec3(5.0, 0.5, 4.4), 8.0, 0.0);
    c.blade(vec3(-4.5, 5.0, 7.0), vec3(4.5, 5.0, 7.0), 1.3, 3.2, 0.0);
    c.blade(vec3(4.5, 9.5, 7.0), vec3(-4.5, 9.5, 7.0), 1.3, 2.8, 0.3);
    c.way(0.0, 0.0, 7.0);
    c.way(0.0, 6.0, 7.0);
    c.way(0.0, 11.5, 7.0);
    c.target(6.0, 8.0, 12.0);
    c.rest(0.0, 12.0, 15.0, 1);

    // Trois balanciers déphasés
    c.hint("Trois plateformes, trois rythmes. Lis le suivant avant de sauter.");
    c.mover(vec3(-7.0, 0.0, 11.0), vec3(7.0, 0.0, 11.0), plate, 4.4, 0.0);
    c.mover(vec3(7.0, 0.8, 23.0), vec3(-7.0, 0.8, 23.0), plate, 4.0, 0.2);
    c.mover(vec3(-7.0, 1.6, 35.0), vec3(7.0, 1.6, 35.0), plate, 3.6, 0.4);
    c.blade(vec3(5.0, 2.6, 29.0), vec3(-5.0, 2.6, 29.0), 1.4, 2.2, 0.0);
    c.way(0.0, 0.0, 11.0);
    c.way(0.0, 0.8, 23.0);
    c.way(0.0, 1.6, 35.0);
    c.target(-8.0, 6.0, 20.0);
    c.rest(0.0, 1.0, 48.0, 0);

    // Le mécanisme final : dalles, mur, lame, plateforme
    c.hint("Le coeur de l'horloge : dalle, mur, lame, plateforme. Sans t'arreter.");
    c.crumble(0.0, 0.0, 9.0, 2.4);
    c.crumble(-1.5, 0.4, 16.5, 2.2);
    c.crumble(0.5, 0.8, 24.0, 2.2);
    c.wall(2.8, 1.0, (29.0, 45.0), (-5.0, 8.0));
    c.blade(vec3(2.0, -1.5, 38.0), vec3(2.0, 6.0, 38.0), 1.5, 2.4, 0.2);
    c.crumble(-2.0, 0.0, 53.0, 2.4);
    c.mover(vec3(-6.0, 0.0, 63.0), vec3(6.0, 3.0, 71.0), plate, 4.2, 0.0);
    c.way(0.0, 0.0, 9.0);
    c.way(-1.5, 0.4, 16.5);
    c.way(0.5, 0.8, 24.0);
    c.way(2.0, 1.5, 32.0);
    c.way(2.0, 1.0, 43.0);
    c.way(-2.0, 0.0, 53.0);
    c.way(0.0, 1.5, 67.0);
    c.target(-6.0, 4.0, 40.0);
    c.rest(0.0, 2.0, 84.0, 0);
    c.target(0.0, 5.0, 14.0);
    c.finish(Mood::Brass)
}

// =============================================================================
// 5. L'Abîme : vitesse
// =============================================================================

fn abyss(mut c: Course) -> Level {
    c.rest(0.0, 0.0, 0.0, 0);
    c.hint("Glisse ({crouch}) dans la pente pour accelerer, saute au bord : l'elan fait le reste.");
    c.slope((-3.5, 3.5), (3.0, 23.0), (0.0, -8.0));
    c.plat((-3.5, 3.5), (23.0, 28.0), -8.0, 1.5);
    c.way(0.0, -4.0, 13.0);
    c.way(0.0, -8.0, 27.0);
    c.target(6.0, -2.0, 34.0);
    c.rest(0.0, -8.0, 60.0, 0);

    // Tunnel bas, à pleine vitesse, puis le vide
    c.hint("Le plafond est bas : reste en glissade, saute a la sortie.");
    c.slope((-3.0, 3.0), (3.0, 19.0), (0.0, -6.0));
    c.plat((-3.0, 3.0), (19.0, 37.0), -6.0, 1.5);
    c.block(vec3(-3.0, -4.7, 21.0), vec3(3.0, -3.5, 35.0), pal::STONE_DARK);
    c.block(vec3(-3.5, -6.0, 21.0), vec3(-3.0, -3.5, 35.0), pal::STONE_DARK);
    c.block(vec3(3.0, -6.0, 21.0), vec3(3.5, -3.5, 35.0), pal::STONE_DARK);
    c.block(vec3(-6.0, -3.5, 21.0), vec3(6.0, 9.0, 22.0), pal::STONE_DARK);
    c.rune(vec3(0.0, -4.6, 20.96), vec3(6.0, 0.12, 0.05));
    c.way(0.0, -3.0, 11.0);
    c.way(0.0, -6.0, 20.0);
    c.way(0.0, -6.0, 36.0);
    c.target(0.0, -5.4, 41.0);
    c.rest(0.0, -7.0, 67.0, 0);

    // Tremplins en série
    c.hint("Vise le centre de chaque tremplin : ils s'enchainent.");
    c.plat((-2.0, 2.0), (9.0, 13.0), 0.0, 1.2);
    c.jump_pad(0.0, 0.0, 11.0, vec3(0.0, 13.0, 16.0));
    c.plat((-2.0, 2.0), (31.0, 35.0), 0.0, 1.2);
    c.jump_pad(0.0, 0.0, 33.0, vec3(-14.0, 14.0, 8.0));
    c.plat((-23.0, -18.0), (42.0, 47.0), 1.0, 1.2);
    c.jump_pad(-20.5, 1.0, 44.5, vec3(0.0, 17.0, 16.0));
    c.way(0.0, 0.5, 11.0);
    c.way(0.0, 0.5, 33.0);
    c.way(-20.5, 1.5, 44.5);
    c.target(-6.0, 7.0, 42.0);
    c.rest(-20.5, 2.0, 81.0, 1);

    // Pentes en escalier coupées de lames
    c.hint("Trois pentes, trois lames basses. Saute les lames, garde la vitesse.");
    for i in 0..3 {
        let (z, y) = (3.0 + i as f32 * 24.0, -5.0 * i as f32);
        c.slope((-3.0, 3.0), (z, z + 13.0), (y, y - 5.0));
        c.plat((-3.0, 3.0), (z + 13.0, z + 16.0), y - 5.0, 1.2);
        c.blade(vec3(-3.0, y - 2.4, z + 8.0), vec3(3.0, y - 2.4, z + 8.0), 0.9, 2.2 + i as f32 * 0.3, i as f32 * 0.3);
        c.way(0.0, y - 5.0, z + 14.5);
    }
    c.target(7.0, -4.0, 48.0);
    c.rest(0.0, -16.0, 96.0, 0);

    // Le grand saut
    c.hint("Le grand saut. Tout droit, tout en bas, sans freiner.");
    c.slope((-4.0, 4.0), (3.0, 37.0), (0.0, -15.0));
    c.plat((-4.0, 4.0), (37.0, 41.0), -15.0, 1.5);
    c.soul(0.0, -13.4, 68.0);
    c.way(0.0, -7.0, 20.0);
    c.way(0.0, -15.0, 40.0);
    c.way(0.0, -14.0, 68.0);
    c.target(8.0, -10.0, 60.0);
    c.rest(0.0, -15.0, 101.0, 0);
    c.target(0.0, 5.0, 14.0);
    c.finish(Mood::Abyss)
}

// =============================================================================
// 6. L'Ascension : l'épreuve finale
// =============================================================================

fn ascension(mut c: Course) -> Level {
    c.rest(0.0, 0.0, 0.0, 0);
    c.hint("Le sommet touche l'eclipse. Commence par grimper.");
    // Cheminée coupée par une lame
    c.wall(-2.1, -1.0, (4.0, 10.0), (-6.0, 15.0));
    c.wall(2.1, 1.0, (4.0, 10.0), (-6.0, 15.0));
    c.blade(vec3(-3.0, 7.0, 7.0), vec3(3.0, 7.0, 7.0), 0.9, 3.0, 0.0);
    for y in [2.0, 4.0, 6.0, 8.0, 10.0, 12.0] {
        c.way(0.0, y, 7.0);
    }
    c.target(0.0, 17.0, 15.0);
    c.rest(0.0, 13.0, 13.0, 0);

    // Tour en colimaçon : corniche, mur, corniche
    c.hint("Fais le tour du donjon : mur, corniche, mur.");
    c.block(vec3(-5.0, -8.0, 9.0), vec3(5.0, 16.0, 35.0), pal::STONE);
    // Runes qui montent en colimaçon : la ligne à suivre sur chaque face
    for (x, y) in [(5.02, 4.2), (-5.02, 8.2)] {
        c.rune(vec3(x, y, 22.0), vec3(0.05, 0.14, 22.0));
    }
    c.rune(vec3(0.0, 2.8, 8.98), vec3(9.6, 0.14, 0.05));
    c.plat((5.0, 7.4), (9.0, 11.0), 1.6, 0.8);
    c.plat((5.0, 7.4), (34.0, 37.4), 3.4, 0.8);
    c.plat((-7.4, -5.0), (34.4, 37.4), 5.4, 0.8);
    c.plat((-7.4, -5.0), (7.0, 9.4), 7.4, 0.8);
    c.way(6.2, 1.6, 10.0);
    c.way(6.0, 3.0, 22.0);
    c.way(6.2, 3.4, 35.7);
    c.way(-6.2, 5.4, 35.9);
    c.way(-6.0, 7.0, 22.0);
    c.way(-6.2, 7.4, 8.2);
    c.target(0.0, 10.0, 41.0);
    c.rest(-14.0, 9.0, 8.2, -1);

    // Âmes en escalier, puis ascenseur
    c.hint("Monte d'ame en ame, l'ascenseur n'attend pas.");
    c.soul(0.0, 2.2, 13.0);
    c.soul(2.0, 3.2, 25.0);
    c.mover(vec3(2.0, 0.0, 36.0), vec3(2.0, 12.0, 36.0), vec3(4.0, 0.5, 4.0), 7.0, 0.0);
    c.blade(vec3(-3.0, 8.0, 36.0), vec3(7.0, 8.0, 36.0), 1.2, 2.6, 0.0);
    c.way(0.0, 1.4, 13.0);
    c.way(2.0, 2.4, 25.0);
    c.way(2.0, 3.0, 36.0);
    c.way(2.0, 11.0, 36.0);
    c.target(-6.0, 9.0, 28.0);
    c.rest(2.0, 12.0, 45.0, 1);

    // Flash, mur, flash
    c.hint("Le mur est plein, la suite aussi. Flash ({flash}), wall run, flash.");
    c.cross_wall((-9.0, 9.0), 9.0, (-10.0, 12.0), 1.0);
    c.wall(2.8, 1.0, (13.0, 29.0), (-6.0, 8.0));
    c.soul(1.6, 2.0, 24.0);
    c.cross_wall((-9.0, 9.0), 33.0, (-10.0, 12.0), 1.0);
    c.way(0.0, 0.5, 5.5);
    c.way(1.8, 1.2, 15.0);
    c.way(1.8, 1.2, 24.0);
    c.way(1.0, 1.0, 30.0);
    c.target(-6.0, 4.0, 21.0);
    c.rest(0.0, 0.0, 42.0, 1);

    // La dernière montée
    c.hint("Derniere station. Dalles, tremplin, mur, ame : ne regarde pas en bas.");
    c.crumble(0.0, 0.5, 8.0, 2.4);
    c.crumble(2.0, 1.2, 14.0, 2.4);
    c.crumble(-1.0, 1.9, 20.0, 2.4);
    c.plat((-2.0, 2.0), (26.0, 30.0), 2.0, 1.2);
    c.jump_pad(0.0, 2.0, 28.0, vec3(0.0, 19.0, 8.0));
    c.wall(-2.8, -1.0, (38.0, 54.0), (3.0, 16.0));
    c.blade(vec3(-2.0, 5.0, 47.0), vec3(-2.0, 14.0, 47.0), 1.5, 2.6, 0.1);
    c.soul(0.0, 10.5, 58.0);
    c.way(0.0, 0.5, 8.0);
    c.way(2.0, 1.2, 14.0);
    c.way(-1.0, 1.9, 20.0);
    c.way(0.0, 2.3, 28.0);
    c.way(-2.0, 10.0, 41.0);
    c.way(-2.0, 9.5, 52.0);
    c.way(0.0, 9.7, 58.0);
    c.target(6.0, 12.0, 44.0);
    c.rest(0.0, 9.0, 72.0, 0);
    c.target(0.0, 6.0, 16.0);
    c.finish(Mood::Zenith)
}

#[cfg(test)]
#[path = "solver.rs"]
mod solver;
