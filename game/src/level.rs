//! Le niveau : une cour de château en ruine sous l'éclipse, entourée de terres
//! calcinées, d'arbres morts, de squelettes géants et d'épées colossales.

use std::f32::consts::{FRAC_PI_2, TAU};

use fastfps_engine::noise::{fbm2, hash2, Rng};
use fastfps_engine::prelude::*;

use crate::assets::{self, ModelId};
use crate::models::{self, pal};
use crate::traps::Traps;

/// `user` des colliders : permet de savoir ce qu'un raycast a touché.
pub const TAG_TERRAIN: u64 = 1;
pub const TAG_PROP: u64 = 2;

const TERRAIN_SIZE: f32 = 260.0;
const TERRAIN_CELLS: u32 = 104;
const ARENA_RADIUS: f32 = 27.0;

/// Objet statique affiché.
pub struct Prop {
    pub mesh: MeshId,
    pub transform: Mat4,
    pub tint: Color,
    pub emissive: f32,
    /// Niveau de détail minimal pour l'afficher (0 = toujours, 1 = moyen, 2 = haut).
    pub detail: usize,
}

/// Tremplin : projette le joueur quand il marche dessus.
pub struct JumpPad {
    pub position: Vec3,
    pub radius: f32,
    pub launch: Vec3,
}

/// Lumière et atmosphère d'un niveau.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    /// Terres désolées sous l'éclipse.
    #[default]
    Wastes,
    /// Au-dessus d'une mer de lave.
    Lava,
    /// Cendre et lune froide (La Gorge).
    Ash,
    /// Mer d'esprits (Les Âmes).
    Souls,
    /// Crépuscule de cuivre (L'Horloge).
    Brass,
    /// Gouffre violet (L'Abîme).
    Abyss,
    /// L'éclipse occupe tout le ciel (L'Ascension).
    Zenith,
}

impl Mood {
    pub fn environment(self) -> Environment {
        let eclipse = Environment {
            sun_direction: vec3(0.12, 0.62, -0.78).normalize(),
            sun_color: Color::hex(0xffa06c),
            sun_intensity: 3.0,
            ambient_sky: Color::hex(0x8a7088).scale(1.0),
            ambient_ground: Color::hex(0x6a4a46).scale(0.9),
            sky_zenith: Color::hex(0x080103),
            sky_horizon: Color::hex(0x521610),
            fog_density: 0.012,
            fog_start: 14.0,
            eclipse: 1.0,
            sun_size: 0.075,
            sky_swirl: 1.0,
            cloud_color: Color::hex(0x0e0203),
            saturation: 0.95,
            contrast: 1.03,
            exposure: 1.0,
            ..Environment::default()
        };
        match self {
            Mood::Wastes => eclipse,
            Mood::Lava => Environment {
                ambient_ground: Color::hex(0xb8401a).scale(0.75),
                haze_color: Color::hex(0xa82c0c).scale(0.7),
                haze_top: -12.0,
                haze_density: 0.02,
                ..eclipse
            },
            Mood::Ash => Environment {
                sun_color: Color::hex(0xc8d4ea),
                sun_intensity: 2.6,
                ambient_sky: Color::hex(0x7c869a),
                ambient_ground: Color::hex(0x4c4a52),
                sky_zenith: Color::hex(0x07090e),
                sky_horizon: Color::hex(0x3a424e),
                cloud_color: Color::hex(0x0b0d12),
                haze_color: Color::hex(0x4a5260),
                haze_top: -6.0,
                haze_density: 0.03,
                ..eclipse
            },
            Mood::Souls => Environment {
                sun_color: Color::hex(0x86f0d8),
                sun_intensity: 2.4,
                ambient_sky: Color::hex(0x4f8a94),
                ambient_ground: Color::hex(0x2a7068),
                sky_zenith: Color::hex(0x02080c),
                sky_horizon: Color::hex(0x0d3a40),
                cloud_color: Color::hex(0x020a0c),
                haze_color: Color::hex(0x0e6a5c),
                haze_top: -10.0,
                haze_density: 0.022,
                ..eclipse
            },
            Mood::Brass => Environment {
                sun_direction: vec3(-0.5, 0.42, -0.76).normalize(),
                sun_color: Color::hex(0xffc474),
                sun_intensity: 3.4,
                ambient_sky: Color::hex(0x8c7a68),
                ambient_ground: Color::hex(0x6e4c30),
                sky_zenith: Color::hex(0x0a0704),
                sky_horizon: Color::hex(0x5c3a1a),
                cloud_color: Color::hex(0x120a04),
                haze_color: Color::hex(0x8a5420),
                haze_top: -8.0,
                haze_density: 0.02,
                ..eclipse
            },
            Mood::Abyss => Environment {
                sun_direction: vec3(0.2, 0.5, -0.84).normalize(),
                sun_color: Color::hex(0xd890ff),
                sun_intensity: 2.6,
                ambient_sky: Color::hex(0x7060a0),
                ambient_ground: Color::hex(0x503070),
                sky_zenith: Color::hex(0x04020c),
                sky_horizon: Color::hex(0x2a1a42),
                cloud_color: Color::hex(0x07030f),
                haze_color: Color::hex(0x3e2860),
                haze_top: -30.0,
                haze_density: 0.02,
                ..eclipse
            },
            Mood::Zenith => Environment {
                sun_direction: vec3(0.05, 0.8, -0.6).normalize(),
                sun_color: Color::hex(0xff7a54),
                sun_intensity: 3.6,
                sun_size: 0.17,
                ambient_sky: Color::hex(0x94606c),
                ambient_ground: Color::hex(0x8a2a1a),
                sky_horizon: Color::hex(0x4a1210),
                haze_color: Color::hex(0x7a2410),
                haze_top: -6.0,
                haze_density: 0.02,
                ..eclipse
            },
        }
    }

    /// Teinte de la mer en contrebas (lave par défaut).
    pub fn sea(self) -> Color {
        match self {
            Mood::Ash => Color::linear(0.35, 1.1, 3.0),
            Mood::Souls => Color::linear(0.12, 3.4, 3.2),
            Mood::Brass => Color::linear(1.0, 1.9, 1.0),
            Mood::Abyss => Color::linear(0.55, 0.9, 4.0),
            _ => Color::WHITE,
        }
    }
}

pub struct Level {
    pub mood: Mood,
    /// Plateformes mobiles, dalles fragiles, âmes, lames.
    pub traps: Traps,
    /// Checkpoint verrouillé tant que les `n` premières cibles ne sont pas détruites : une chute
    /// ramène ainsi toujours là où il reste une cible (vide : aucun verrou).
    pub gates: Vec<usize>,
    /// Points de passage entre chaque checkpoint et le suivant.
    pub route: Vec<Vec<Vec3>>,
    pub props: Vec<Prop>,
    /// Checkpoints : (point de réapparition, position de la flamme du brasero).
    pub checkpoints: Vec<(Vec3, Vec3)>,
    /// Sous cette altitude, le joueur réapparaît.
    pub kill_y: f32,
    /// Orientation de départ (radians).
    pub spawn_yaw: f32,
    /// Astuces affichées dans une zone (centre, rayon, texte). `{dash}`, `{flash}`… sont
    /// remplacés par la touche choisie.
    pub hints: Vec<(Vec3, f32, &'static str)>,
    /// Amplitude du flottement des cibles.
    pub target_bob: f32,
    /// Zones mortelles (lave).
    pub kill_boxes: Vec<Aabb>,
    /// Points d'apparition des ennemis (mode Horde).
    pub spawn_points: Vec<Vec3>,
    pub pads: Vec<JumpPad>,
    pub pad_glow: MeshId,
    /// Position des flammes des braseros.
    pub braziers: Vec<Vec3>,
    pub flame_mesh: MeshId,
    /// Bassins de lave (centre, rayon).
    pub lava: Vec<(Vec3, f32)>,
    pub spawn: Vec3,
    pub target_spots: Vec<Vec3>,
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Grande zone plate au centre (cour + parkour), collines déchiquetées tout autour.
fn terrain_height(x: f32, z: f32) -> f32 {
    let d = (x * x + z * z).sqrt();
    let hills = smoothstep(50.0, 110.0, d);
    let big = fbm2(x * 0.018 + 100.0, z * 0.018 + 100.0, 4, 1);
    let ridges = 1.0 - (fbm2(x * 0.035, z * 0.035, 3, 9) * 2.0 - 1.0).abs(); // crêtes acérées
    let small = fbm2(x * 0.11, z * 0.11, 2, 2) - 0.5;
    hills * (3.0 + big * 24.0 + ridges * ridges * 14.0) + small * (0.3 + hills * 2.5)
}

fn terrain_color(center: Vec3, normal: Vec3) -> Color {
    let v = hash2((center.x * 2.0) as i32, (center.z * 2.0) as i32, 5);
    let d = (center.x * center.x + center.z * center.z).sqrt();
    let blood = fbm2(center.x * 0.03, center.z * 0.03, 2, 33);
    if d < ARENA_RADIUS + 1.5 {
        // Dalles de la cour, quelques taches sombres
        let base = Color::hex(0x5a5250).lerp(Color::hex(0x48413f), v);
        if blood > 0.62 { base.lerp(Color::hex(pal::BLOOD), 0.45) } else { base }
    } else if normal.y < 0.78 {
        Color::hex(0x3a3438).lerp(Color::hex(0x2a2528), v) // basalte
    } else if center.y > 26.0 {
        Color::hex(0x5b2a2a).lerp(Color::hex(0x4a2222), v) // sommets rougis
    } else if blood > 0.6 {
        Color::hex(0x4e231d).lerp(Color::hex(0x5e2a20), v) // terre ensanglantée
    } else {
        Color::hex(0x3d3431).lerp(Color::hex(0x4a3c33), v) // cendre et terre morte
    }
}

/// Hauteur du terrain sous (x, z), mesurée par raycast (exacte même entre les sommets).
fn ground(world: &CollisionWorld, x: f32, z: f32) -> f32 {
    let ray = Ray::new(vec3(x, 500.0, z), Vec3::NEG_Y);
    world
        .raycast_filtered(&ray, 1000.0, |_, user| user == TAG_TERRAIN)
        .map_or(0.0, |h| h.point.y)
}

pub(crate) struct Builder<'a, 'b> {
    /// `None` : construction sans GPU (tests de physique).
    pub ctx: Option<&'a mut Context<'b>>,
    pub world: &'a mut CollisionWorld,
    pub props: Vec<Prop>,
}

impl Builder<'_, '_> {
    /// Envoie un mesh au GPU (ou rien en mode test).
    pub fn mesh(&mut self, data: &MeshData) -> MeshId {
        match &mut self.ctx {
            Some(ctx) => ctx.create_mesh(&models::dress(data.clone(), Surface::default())),
            None => MeshId::NONE,
        }
    }

    /// Objet affiché + collider (le mesh visuel sert de collision).
    pub fn solid(&mut self, mesh: MeshId, data: &MeshData, transform: Mat4) {
        self.world.add_mesh(data, transform, TAG_PROP);
        self.props.push(Prop { mesh, transform, tint: Color::WHITE, emissive: 0.0, detail: 0 });
    }

    /// Crée le mesh puis l'ajoute comme objet solide.
    pub fn solid_new(&mut self, data: &MeshData, transform: Mat4) -> MeshId {
        let mesh = self.mesh(data);
        self.solid(mesh, data, transform);
        mesh
    }

    pub fn decor(&mut self, mesh: MeshId, transform: Mat4, emissive: f32, detail: usize) {
        self.props.push(Prop { mesh, transform, tint: Color::WHITE, emissive, detail });
    }

    fn ground(&self, x: f32, z: f32) -> f32 {
        ground(self.world, x, z)
    }
}

pub fn build(ctx: &mut Context, world: &mut CollisionWorld) -> Level {
    let mut rng = Rng::new(1337);

    // --- Terrain ---
    let terrain = MeshData::terrain(TERRAIN_SIZE, TERRAIN_CELLS, terrain_height, terrain_color);
    world.add_mesh(&terrain, Mat4::IDENTITY, TAG_TERRAIN);
    let terrain_mesh = ctx.create_mesh(&terrain);

    let mut b = Builder { ctx: Some(ctx), world, props: Vec::new() };
    b.decor(terrain_mesh, Mat4::IDENTITY, 0.0, 0);
    let mut braziers = Vec::new();

    // --- Remparts de la cour (assez hauts pour le wall run, avec des brèches) ---
    let wall_data = assets::load(ModelId::Wall).body;
    let wall_mesh = b.mesh(&wall_data);
    for i in 0..12 {
        let a = i as f32 / 12.0 * TAU;
        let (x, z) = (a.cos() * ARENA_RADIUS, a.sin() * ARENA_RADIUS);
        let y = b.ground(x, z) + 2.2;
        let t = Mat4::from_rotation_translation(Quat::from_rotation_y(-a - FRAC_PI_2), vec3(x, y, z));
        b.solid(wall_mesh, &wall_data, t);
    }

    // --- Caisses cerclées de fer (x, z, étage, rotation) ---
    let crate_data = assets::load(ModelId::Crate).body;
    let crate_mesh = b.mesh(&crate_data);
    let crates = [
        (6.0, 5.0, 0, 0.2),
        (6.0, 5.0, 1, 0.6),
        (7.8, 5.4, 0, 0.0),
        (-9.0, -4.0, 0, 0.7),
        (-10.6, -2.6, 0, 0.1),
        (-9.7, -3.3, 1, 0.4),
        (3.0, -12.0, 0, 0.0),
        (19.0, -5.0, 0, 0.3),
        (-4.0, 13.0, 0, 0.9),
        (-5.6, 14.2, 0, 0.2),
        (-18.0, 8.0, 0, 0.5),
    ];
    for (x, z, level, rot) in crates {
        let y = b.ground(x, z) + 0.8 + level as f32 * 1.6;
        b.solid(crate_mesh, &crate_data, Mat4::from_rotation_translation(Quat::from_rotation_y(rot), vec3(x, y, z)));
    }

    // --- Blocs de pierre brisés (couvertures) et colonnes gothiques ---
    for (i, (x, z, rot)) in [(0.0, -4.0, 0.0), (-14.0, -12.0, 0.9), (15.0, 9.0, -0.6)].into_iter().enumerate() {
        let y = b.ground(x, z) + 0.5;
        let data = models::broken_block(vec3(4.0, 1.2, 0.8), 10 + i as u32);
        b.solid_new(&data, Mat4::from_rotation_translation(Quat::from_rotation_y(rot), vec3(x, y, z)));
    }
    for (i, (x, z)) in [(-6.0, -16.0), (8.0, 16.0), (-17.0, 0.0), (20.0, 2.0)].into_iter().enumerate() {
        let data = models::broken_column(3.4 + i as f32 * 0.4, 20 + i as u32 * 3);
        b.solid_new(&data, Mat4::from_translation(vec3(x, b.ground(x, z) - 0.1, z)));
    }

    // --- Autel surélevé + rampe ---
    let (px, pz) = (12.0, -14.0);
    let g = b.ground(px, pz + 4.0);
    let altar = {
        let mut m = MeshBuilder::new();
        m.append(&MeshData::cuboid(vec3(8.0, 0.6, 8.0), Color::hex(pal::STONE_DARK)), Mat4::IDENTITY);
        m.append(&MeshData::cuboid(vec3(7.0, 0.2, 7.0), Color::hex(pal::STONE)), Mat4::from_translation(vec3(0.0, 0.35, 0.0)));
        m.build()
    };
    b.solid_new(&altar, Mat4::from_translation(vec3(px, g + 3.7, pz)));
    let leg = MeshData::cylinder(0.32, 4.0, 6, Color::hex(pal::IRON));
    let leg_mesh = b.mesh(&leg);
    for (dx, dz) in [(-3.4, -3.4), (3.4, -3.4), (-3.4, 3.4), (3.4, 3.4)] {
        b.solid(leg_mesh, &leg, Mat4::from_translation(vec3(px + dx, g - 0.5, pz + dz)));
    }
    let ramp = MeshData::ramp(vec3(3.0, 4.0, 8.0), Color::hex(pal::STONE));
    b.solid_new(&ramp, Mat4::from_translation(vec3(px, g + 2.0, pz + 8.0)));
    braziers.push(vec3(px - 3.0, g + 4.0, pz - 3.0));
    braziers.push(vec3(px + 3.0, g + 4.0, pz - 3.0));

    // =========================================================================
    // Zone de parkour
    // =========================================================================

    // 1. Couloir de wall run (nord) : deux murs noirs gravés de runes rouges.
    let g = b.ground(0.0, -39.5);
    let lane_wall = MeshData::cuboid(vec3(26.0, 7.0, 1.0), Color::hex(pal::STONE_DARK));
    let lane_mesh = b.mesh(&lane_wall);
    for z in [-36.0, -43.0] {
        b.solid(lane_mesh, &lane_wall, Mat4::from_translation(vec3(0.0, g + 3.5, z)));
    }
    let rune_strip = b.mesh(&MeshData::cuboid(vec3(26.0, 0.18, 0.05), Color::hex(pal::RUNE)));
    for z in [-36.52, -42.48] {
        for y in [2.2, 4.6] {
            b.decor(rune_strip, Mat4::from_translation(vec3(0.0, g + y, z)), 0.95, 0);
        }
    }

    // 2. Cheminée (est) : deux monolithes d'obsidienne à grimper en wall jumps.
    let g = b.ground(37.5, 0.0);
    let monolith = MeshData::cuboid(vec3(1.0, 10.0, 5.0), Color::hex(pal::OBSIDIAN));
    let monolith_mesh = b.mesh(&monolith);
    for x in [35.4, 39.6] {
        b.solid(monolith_mesh, &monolith, Mat4::from_translation(vec3(x, g + 5.0, 0.0)));
    }
    let landing = MeshData::cuboid(vec3(4.0, 0.6, 5.0), Color::hex(pal::STONE_DARK));
    b.solid_new(&landing, Mat4::from_translation(vec3(42.1, g + 9.7, 0.0)));
    let support = MeshData::cylinder(0.35, 9.5, 6, Color::hex(pal::IRON));
    b.solid_new(&support, Mat4::from_translation(vec3(43.3, g - 0.1, 0.0)));
    braziers.push(vec3(43.3, g + 10.0, 1.8));

    // 3. Tour d'escalade (ouest) : blocs de ruine de +2.2 m.
    let g = b.ground(-36.0, 0.0);
    for (i, z) in [-6.0f32, -3.0, 0.0, 3.0, 6.0].into_iter().enumerate() {
        let h = 2.2 * (i + 1) as f32;
        let shade = Color::hex(pal::STONE_LIGHT).lerp(Color::hex(pal::STONE_DARK), i as f32 / 4.0);
        b.solid_new(&MeshData::cuboid(vec3(3.0, h, 3.0), shade), Mat4::from_translation(vec3(-36.0, g + h * 0.5, z)));
    }
    braziers.push(vec3(-36.0, g + 11.0, 7.0));

    // 4. Tremplins : cercles de runes
    let pad = assets::load(ModelId::Pad);
    let pad_mesh = b.mesh(&pad.body);
    let pad_glow = b.mesh(&pad.glow);
    let mut pads = Vec::new();
    for (x, z, launch) in [
        (-12.0, 12.0, vec3(0.0, 17.0, 0.0)),
        (-31.0, 10.0, vec3(0.0, 18.5, -3.0)),
        (30.0, -8.0, vec3(4.0, 19.0, 4.0)),
    ] {
        let p = vec3(x, b.ground(x, z), z);
        b.world.add_mesh(&MeshData::cylinder(1.4, 0.2, 10, Color::WHITE), Mat4::from_translation(p), TAG_PROP);
        b.decor(pad_mesh, Mat4::from_translation(p), 0.0, 0);
        pads.push(JumpPad { position: p + Vec3::Y * 0.25, radius: 1.3, launch });
    }

    // --- Braseros dans la cour ---
    let brazier_data = assets::load(ModelId::Brazier).body;
    let brazier_mesh = b.mesh(&brazier_data);
    let brazier_collider = MeshData::cylinder(0.5, 1.9, 6, Color::WHITE);
    for i in 0..8 {
        let a = (i as f32 + 0.5) / 8.0 * TAU;
        let (x, z) = (a.cos() * 23.0, a.sin() * 23.0);
        let p = vec3(x, b.ground(x, z), z);
        b.world.add_mesh(&brazier_collider, Mat4::from_translation(p), TAG_PROP);
        b.decor(brazier_mesh, Mat4::from_translation(p), 0.0, 0);
        braziers.push(p + Vec3::Y * 1.75);
    }
    // Braseros des sommets (posés sur les plateformes)
    for &top in &braziers[..4] {
        let base = top - Vec3::Y * 1.75;
        b.decor(brazier_mesh, Mat4::from_translation(base), 0.0, 0);
    }

    // =========================================================================
    // Terres désolées
    // =========================================================================

    // Arbres morts (3 variantes)
    let trees: Vec<(MeshId, MeshData)> = (0..3)
        .map(|i| {
            let (full, trunk) = models::dead_tree(300 + i);
            (b.mesh(&full), trunk)
        })
        .collect();
    let mut placed = 0;
    while placed < 90 {
        let a = rng.range(0.0, TAU);
        let d = rng.range(32.0, TERRAIN_SIZE * 0.46);
        let (x, z) = (a.cos() * d, a.sin() * d);
        let y = b.ground(x, z);
        if y > 24.0 || (d < 48.0 && (x.abs() < 15.0 || z.abs() < 10.0)) {
            continue; // pas sur les sommets ni dans la zone de parkour
        }
        let s = rng.range(0.8, 1.5);
        let t = Mat4::from_scale_rotation_translation(Vec3::splat(s), Quat::from_rotation_y(rng.range(0.0, TAU)), vec3(x, y - 0.2, z));
        let (mesh, trunk) = &trees[placed % 3];
        b.world.add_mesh(trunk, t, TAG_PROP);
        b.decor(*mesh, t, 0.0, 0);
        placed += 1;
    }

    // Rochers de basalte
    let rocks: Vec<(MeshData, MeshId)> = (0..4)
        .map(|i| {
            let data = models::basalt_rock(40 + i);
            let id = b.mesh(&data);
            (data, id)
        })
        .collect();
    for i in 0..50 {
        let a = rng.range(0.0, TAU);
        let d = if i < 6 { rng.range(10.0, ARENA_RADIUS - 4.0) } else { rng.range(50.0, TERRAIN_SIZE * 0.46) };
        let (x, z) = (a.cos() * d, a.sin() * d);
        let s = rng.range(0.6, 2.2);
        let scale = vec3(s * rng.range(0.9, 1.4), s * rng.range(0.5, 0.9), s * rng.range(0.9, 1.4));
        let rot = Quat::from_euler(EulerRot::YXZ, rng.range(0.0, TAU), rng.range(-0.2, 0.2), rng.range(-0.2, 0.2));
        let t = Mat4::from_scale_rotation_translation(scale, rot, vec3(x, b.ground(x, z) + scale.y * 0.2, z));
        let (data, mesh) = &rocks[rng.below(4) as usize];
        b.solid(*mesh, data, t);
    }

    // Aiguilles rocheuses sur les collines
    let spires: Vec<(MeshData, MeshId)> = (0..3)
        .map(|i| {
            let data = models::spire(60 + i);
            let id = b.mesh(&data);
            (data, id)
        })
        .collect();
    for _ in 0..22 {
        let a = rng.range(0.0, TAU);
        let d = rng.range(70.0, 125.0);
        let (x, z) = (a.cos() * d, a.sin() * d);
        let (r, h) = (rng.range(2.0, 4.5), rng.range(12.0, 30.0));
        let rot = Quat::from_euler(EulerRot::YXZ, rng.range(0.0, TAU), rng.range(-0.15, 0.15), rng.range(-0.15, 0.15));
        let t = Mat4::from_scale_rotation_translation(vec3(r, h, r), rot, vec3(x, b.ground(x, z) - 2.0, z));
        let (data, mesh) = &spires[rng.below(3) as usize];
        b.solid(*mesh, data, t);
    }

    // Épées colossales plantées dans les collines
    let sword = b.mesh(&assets::load(ModelId::Sword).body);
    for (a, d, tilt) in [(0.4f32, 100.0f32, 0.18f32), (2.2, 92.0, -0.22), (3.6, 110.0, 0.12), (5.1, 96.0, -0.15)] {
        let (x, z) = (a.cos() * d, a.sin() * d);
        let rot = Quat::from_rotation_y(rng.range(0.0, TAU)) * Quat::from_rotation_z(tilt);
        b.decor(sword, Mat4::from_rotation_translation(rot, vec3(x, b.ground(x, z) - 2.0, z)), 0.0, 0);
    }

    // Squelettes géants
    for (x, z, yaw, seed) in [(-62.0, 42.0, 0.6, 1), (58.0, -62.0, 2.4, 2), (70.0, 45.0, -0.8, 3)] {
        let data = models::giant_skeleton(seed);
        let t = Mat4::from_rotation_translation(Quat::from_rotation_y(yaw), vec3(x, b.ground(x, z) - 2.5, z));
        b.solid_new(&data, t);
    }

    // Bassins de lave dans les creux
    let mut lava = Vec::new();
    for (x, z, r) in [(-55.0, -30.0, 4.0), (45.0, 30.0, 3.5), (-30.0, 60.0, 4.5), (20.0, 62.0, 3.0), (66.0, -15.0, 3.8)] {
        let y = b.ground(x, z);
        let pool = b.mesh(&models::lava_pool(r));
        let crust = b.mesh(&models::lava_crust(r));
        b.decor(crust, Mat4::from_translation(vec3(x, y - 0.05, z)), 0.0, 0);
        b.decor(pool, Mat4::from_translation(vec3(x, y - 0.02, z)), 1.0, 0);
        lava.push((vec3(x, y + 0.4, z), r));
    }

    // Pieux, os, herbe morte : détails (réglage « Détails du décor »)
    let stake_meshes: Vec<MeshId> = (0..3).map(|i| b.mesh(&models::stakes(500 + i))).collect();
    for i in 0..45 {
        let a = rng.range(0.0, TAU);
        let d = rng.range(32.0, 115.0);
        let (x, z) = (a.cos() * d, a.sin() * d);
        let t = Mat4::from_rotation_translation(Quat::from_rotation_y(rng.range(0.0, TAU)), vec3(x, b.ground(x, z), z));
        b.decor(stake_meshes[i % 3], t, 0.0, 1);
    }
    let bone = b.mesh(&models::bone_shard());
    for i in 0..500 {
        let a = rng.range(0.0, TAU);
        let d = rng.range(6.0, 110.0);
        let (x, z) = (a.cos() * d, a.sin() * d);
        let t = Mat4::from_scale_rotation_translation(
            Vec3::splat(rng.range(0.7, 1.6)),
            Quat::from_rotation_y(rng.range(0.0, TAU)),
            vec3(x, b.ground(x, z), z),
        );
        b.decor(bone, t, 0.0, if i % 2 == 0 { 1 } else { 2 });
    }
    let tufts: Vec<MeshId> = (0..3).map(|i| b.mesh(&models::dead_grass(900 + i))).collect();
    let mut count = 0;
    while count < 2500 {
        let a = rng.range(0.0, TAU);
        let d = rng.range(ARENA_RADIUS + 2.0, 115.0);
        let (x, z) = (a.cos() * d, a.sin() * d);
        let y = b.ground(x, z);
        if y > 22.0 {
            continue;
        }
        let t = Mat4::from_scale_rotation_translation(
            Vec3::splat(rng.range(0.8, 1.5)),
            Quat::from_rotation_y(rng.range(0.0, TAU)),
            vec3(x, y - 0.05, z),
        );
        b.decor(tufts[count % 3], t, 0.0, if count % 5 < 2 { 1 } else { 2 });
        count += 1;
    }

    // --- Points d'apparition de la Horde : dans les brèches des remparts ---
    let spawn_points = (0..12)
        .map(|i| {
            let a = (i as f32 + 0.5) / 12.0 * TAU;
            let (x, z) = (a.cos() * 31.0, a.sin() * 31.0);
            vec3(x, b.ground(x, z) + 0.1, z)
        })
        .collect();

    // --- Cibles (dont certaines en hauteur, à atteindre en parkour) ---
    let spots = [
        (0.0, -10.0, 2.2),
        (9.0, 9.0, 2.0),
        (-9.0, 9.0, 2.6),
        (-15.0, -4.0, 2.0),
        (12.0, -14.0, 6.2),
        (18.0, 4.0, 2.5),
        (-3.0, 19.0, 3.0),
        (2.0, -22.0, 4.0),
        (0.0, -39.5, 4.5),  // couloir de wall run
        (8.0, -39.5, 5.5),
        (42.1, 0.0, 11.6),  // haut de la cheminée
        (-36.0, 6.0, 13.0), // haut de la tour
        (-12.0, 12.0, 8.0), // au-dessus du tremplin
    ];
    let target_spots = spots.iter().map(|&(x, z, h)| vec3(x, b.ground(x, z) + h, z)).collect();
    let spawn = vec3(0.0, b.ground(0.0, 20.0) + 0.1, 20.0);
    let flame_mesh = b.mesh(&models::flame());

    Level {
        mood: Mood::Wastes,
        traps: Traps::default(),
        gates: Vec::new(),
        route: Vec::new(),
        props: b.props,
        checkpoints: Vec::new(),
        kill_y: -40.0,
        spawn_yaw: 0.0,
        hints: Vec::new(),
        target_bob: 0.45,
        kill_boxes: Vec::new(),
        spawn_points,
        pads,
        pad_glow,
        braziers,
        flame_mesh,
        lava,
        spawn,
        target_spots,
    }
}
