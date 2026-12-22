//! Modèles low-poly de l'univers « dark fantasy sous l'éclipse ».
//! Tout est généré par code à partir des formes du moteur.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use fastfps_engine::noise::Rng;
use fastfps_engine::prelude::*;

/// Palette de l'univers.
pub mod pal {
    pub const STONE: u32 = 0x4a4246;
    pub const STONE_DARK: u32 = 0x332d31;
    pub const STONE_LIGHT: u32 = 0x5e5459;
    pub const OBSIDIAN: u32 = 0x1d181e;
    pub const IRON: u32 = 0x4a4850;
    pub const IRON_DARK: u32 = 0x333139;
    pub const RUST: u32 = 0x6e3424;
    pub const BRASS: u32 = 0x8a6a2e;
    pub const WOOD_DARK: u32 = 0x3a281c;
    pub const LEATHER: u32 = 0x5a3624;
    pub const BONE: u32 = 0xcfc2a0;
    pub const BLOOD: u32 = 0x8a1410;
    pub const LAVA: u32 = 0xff4a12;
    pub const RUNE: u32 = 0xff2a10;
}

/// Matière de chaque couleur de la palette.
const SURFACES: &[(u32, Surface)] = &[
    (pal::STONE, MASONRY),
    (pal::STONE_DARK, MASONRY),
    (pal::STONE_LIGHT, MASONRY),
    (pal::OBSIDIAN, Surface::new(0.3, 0.0, Texture::Rock)),
    (pal::IRON, STEEL),
    (pal::IRON_DARK, STEEL),
    (0x6a6672, STEEL),
    (0x45424c, STEEL),
    (0x5a5860, STEEL),
    (pal::RUST, Surface::new(0.8, 0.4, Texture::Metal)),
    (pal::BRASS, Surface::new(0.32, 1.0, Texture::Metal)),
    (pal::WOOD_DARK, ORGANIC),
    (pal::LEATHER, Surface::new(0.6, 0.0, Texture::Organic)),
    (pal::BONE, Surface::new(0.55, 0.0, Texture::Organic)),
    (0x2a1f1a, ORGANIC), // écorce
    (pal::LAVA, Surface::new(1.0, 0.0, Texture::Lava)),
    (pal::RUNE, SMOOTH),
    (0xffffff, SMOOTH),
];

pub const MASONRY: Surface = Surface::new(0.82, 0.0, Texture::Masonry);
pub const STEEL: Surface = Surface::new(0.42, 0.85, Texture::Metal);
pub const ORGANIC: Surface = Surface::new(0.75, 0.0, Texture::Organic);
/// Chair humide des démons.
pub const FLESH: Surface = Surface::new(0.45, 0.0, Texture::Organic);
pub const SMOOTH: Surface = Surface::new(0.7, 0.0, Texture::Smooth);

/// Donne leur matière aux faces qui n'en ont pas encore, d'après leur couleur ;
/// celles dont la couleur n'est pas dans la palette reçoivent `other`.
pub fn dress(mut data: MeshData, other: Surface) -> MeshData {
    let plain = Surface::default().pack();
    let known: Vec<([f32; 3], [u8; 4])> = SURFACES.iter().map(|(hex, s)| (c(*hex).rgb(), s.pack())).collect();
    for v in &mut data.vertices {
        if v.surface == plain {
            let same = |a: [f32; 3]| a.iter().zip(v.color).all(|(x, y)| (x - y).abs() < 1e-4);
            v.surface = known.iter().find(|(color, _)| same(*color)).map_or(other.pack(), |(_, s)| *s);
        }
    }
    data
}

fn c(hex: u32) -> Color {
    Color::hex(hex)
}

/// Mur de château avec créneaux.
pub fn castle_wall(len: f32, h: f32, thick: f32) -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::cuboid(vec3(len, h, thick), c(pal::STONE)), Mat4::IDENTITY);
    // Soubassement plus large
    b.append(
        &MeshData::cuboid(vec3(len, 0.6, thick + 0.4), c(pal::STONE_DARK)),
        Mat4::from_translation(vec3(0.0, -h * 0.5 + 0.3, 0.0)),
    );
    // Créneaux
    let n = (len / 1.6).floor() as i32;
    for i in 0..n {
        let x = -len * 0.5 + 0.4 + i as f32 * (len - 0.8) / (n - 1).max(1) as f32;
        let shade = if i % 2 == 0 { pal::STONE_LIGHT } else { pal::STONE };
        b.append(
            &MeshData::cuboid(vec3(0.8, 0.9, thick + 0.1), c(shade)),
            Mat4::from_translation(vec3(x, h * 0.5 + 0.45, 0.0)),
        );
    }
    b.build()
}

/// Caisse en bois sombre cerclée de fer.
pub fn iron_crate(size: f32) -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::cuboid(Vec3::splat(size), c(pal::WOOD_DARK)), Mat4::IDENTITY);
    for y in [-0.32, 0.32] {
        b.append(
            &MeshData::cuboid(vec3(size + 0.04, size * 0.1, size + 0.04), c(pal::IRON)),
            Mat4::from_translation(vec3(0.0, y * size, 0.0)),
        );
    }
    b.append(
        &MeshData::cuboid(vec3(size * 0.1, size + 0.04, size + 0.04), c(pal::IRON)),
        Mat4::IDENTITY,
    );
    b.build()
}

/// Bloc de pierre brisé (couverture).
pub fn broken_block(size: Vec3, seed: u32) -> MeshData {
    MeshData::cuboid(size, c(pal::STONE_DARK)).jittered(0.12, seed)
}

/// Colonne gothique brisée, base à l'origine.
pub fn broken_column(h: f32, seed: u32) -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::cuboid(vec3(1.7, 0.5, 1.7), c(pal::STONE_DARK)), Mat4::from_translation(vec3(0.0, 0.25, 0.0)));
    b.append(
        &MeshData::cylinder(0.62, h, 8, c(pal::STONE)).jittered(0.06, seed),
        Mat4::from_translation(vec3(0.0, 0.5, 0.0)),
    );
    // Sommet cassé en biais
    b.append(
        &MeshData::cylinder(0.62, 0.6, 8, c(pal::STONE_LIGHT)).jittered(0.18, seed + 1),
        Mat4::from_rotation_translation(Quat::from_rotation_z(0.35), vec3(0.1, h + 0.5, 0.0)),
    );
    b.build()
}

/// Disque de runes (tremplin) : fer sombre + anneau lumineux (dessiné à part).
pub fn rune_pad_base() -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::cylinder(1.4, 0.2, 10, c(pal::IRON_DARK)), Mat4::IDENTITY);
    for i in 0..5 {
        let a = i as f32 / 5.0 * TAU;
        b.append(
            &MeshData::cone(0.18, 0.5, 4, c(pal::IRON)),
            Mat4::from_translation(vec3(a.cos() * 1.25, 0.2, a.sin() * 1.25)),
        );
    }
    b.build()
}

pub fn rune_pad_glow() -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::cylinder(1.0, 0.24, 10, Color::WHITE), Mat4::IDENTITY);
    b.build()
}

/// Arbre mort, tordu. Base à l'origine. `trunk` = partie utilisée comme collision.
pub fn dead_tree(seed: u64) -> (MeshData, MeshData) {
    let mut rng = Rng::new(seed);
    let bark = c(0x2a1f1a);
    let h = rng.range(3.5, 5.5);
    let trunk = MeshData::cone(0.35, h, 6, bark).jittered(0.08, seed as u32);
    let mut b = MeshBuilder::new();
    b.append(&trunk, Mat4::IDENTITY);
    for i in 0..rng.below(3) + 4 {
        let y = h * rng.range(0.35, 0.85);
        let yaw = i as f32 * 2.3 + rng.range(-0.4, 0.4);
        let tilt = rng.range(0.6, 1.1);
        let len = rng.range(1.2, 2.4) * (1.0 - y / h * 0.5);
        let rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_z(-tilt);
        b.append(
            &MeshData::cone(0.12, len, 4, bark),
            Mat4::from_rotation_translation(rot, vec3(0.0, y, 0.0)),
        );
    }
    (b.build(), MeshData::cylinder(0.3, h * 0.8, 6, bark))
}

/// Grappe de pieux en bois plantés dans le sol.
pub fn stakes(seed: u64) -> MeshData {
    let mut rng = Rng::new(seed);
    let mut b = MeshBuilder::new();
    for _ in 0..rng.below(4) + 3 {
        let h = rng.range(1.5, 3.2);
        let rot = Quat::from_euler(EulerRot::YXZ, rng.range(0.0, TAU), rng.range(-0.25, 0.25), rng.range(-0.25, 0.25));
        let p = vec3(rng.range(-1.0, 1.0), -0.2, rng.range(-1.0, 1.0));
        b.append(&MeshData::cone(0.09, h, 5, c(pal::WOOD_DARK)), Mat4::from_rotation_translation(rot, p));
    }
    b.build()
}

/// Éclat d'os.
pub fn bone_shard() -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(
        &MeshData::cylinder(0.04, 0.5, 5, c(pal::BONE)),
        Mat4::from_rotation_translation(Quat::from_rotation_z(FRAC_PI_2), vec3(0.25, 0.04, 0.0)),
    );
    for x in [0.0, 0.5] {
        b.append(&MeshData::icosphere(0.07, 0, c(pal::BONE)), Mat4::from_translation(vec3(x, 0.05, 0.0)));
    }
    b.build()
}

/// Touffe d'herbe morte.
pub fn dead_grass(seed: u64) -> MeshData {
    let mut rng = Rng::new(seed);
    let mut b = MeshBuilder::new();
    for _ in 0..6 {
        let a = rng.range(0.0, TAU);
        let (s, co) = a.sin_cos();
        let side = Vec3::new(co, 0.0, s) * 0.05;
        let base = Vec3::new(rng.range(-0.15, 0.15), 0.0, rng.range(-0.15, 0.15));
        let lean = Vec3::new(rng.range(-0.2, 0.2), 0.0, rng.range(-0.2, 0.2));
        let tip = base + lean + Vec3::Y * rng.range(0.25, 0.5);
        let color = c(0x5a4a32).lerp(c(0x7a6a48), rng.next_f32());
        b.triangle(base - side, base + side, tip, color);
        b.triangle(base + side, base - side, tip, color);
    }
    b.build()
}

/// Rocher de basalte.
pub fn basalt_rock(seed: u32) -> MeshData {
    MeshData::icosphere(1.0, 1, c(0x3b3637)).jittered(0.25, seed)
}

/// Aiguille rocheuse géante.
pub fn spire(seed: u32) -> MeshData {
    MeshData::cone(1.0, 1.0, 5, c(0x2e292b)).jittered(0.12, seed)
}

/// Épée colossale plantée dans le sol (pointe vers le bas, origine = point d'entrée dans le sol).
pub fn giant_sword() -> MeshData {
    let iron = c(0x4a4a52);
    let mut b = MeshBuilder::new();
    // Lame (la partie enterrée est sous l'origine)
    b.append(&MeshData::cuboid(vec3(2.2, 26.0, 0.45), iron), Mat4::from_translation(vec3(0.0, 7.0, 0.0)));
    b.append(&MeshData::cuboid(vec3(0.5, 26.0, 0.55), c(0x3a3a42)), Mat4::from_translation(vec3(0.0, 7.0, 0.0)));
    // Garde
    b.append(&MeshData::cuboid(vec3(8.0, 1.0, 1.1), c(pal::RUST)), Mat4::from_translation(vec3(0.0, 20.5, 0.0)));
    for x in [-4.0f32, 4.0] {
        b.append(
            &MeshData::cone(0.55, 1.6, 5, c(pal::RUST)),
            Mat4::from_rotation_translation(Quat::from_rotation_z(-x.signum() * FRAC_PI_2), vec3(x, 20.5, 0.0)),
        );
    }
    // Poignée et pommeau
    b.append(&MeshData::cylinder(0.4, 5.0, 6, c(pal::LEATHER)), Mat4::from_translation(vec3(0.0, 21.0, 0.0)));
    b.append(&MeshData::icosphere(0.9, 0, c(pal::RUST)), Mat4::from_translation(vec3(0.0, 26.5, 0.0)));
    b.build()
}

/// Squelette de créature géante : colonne + côtes en arches + crâne.
pub fn giant_skeleton(seed: u64) -> MeshData {
    let mut rng = Rng::new(seed);
    let bone = c(pal::BONE);
    let bone_dark = c(0xa89a7a);
    let mut b = MeshBuilder::new();
    let len = 26.0;
    // Colonne vertébrale
    let segs = 13;
    for i in 0..segs {
        let x = -len * 0.5 + i as f32 * len / segs as f32;
        b.append(
            &MeshData::cylinder(0.55, len / segs as f32 * 0.8, 6, if i % 2 == 0 { bone } else { bone_dark }),
            Mat4::from_rotation_translation(Quat::from_rotation_z(-FRAC_PI_2), vec3(x, 7.0, 0.0)),
        );
    }
    // Côtes : arcs de part et d'autre
    for r in 0..8 {
        let x = -len * 0.35 + r as f32 * 2.4;
        let size = 1.0 - (r as f32 - 2.5).abs() * 0.08;
        for side in [-1.0f32, 1.0] {
            let mut prev = vec3(x, 7.0, 0.0);
            for k in 1..=8 {
                let t = k as f32 / 8.0;
                let a = t * PI * 0.62;
                let p = vec3(x + t * 1.5, 7.0 * size * a.cos(), side * 5.5 * size * a.sin());
                let d = p - prev;
                let rot = Quat::from_rotation_arc(Vec3::Y, d.normalize());
                b.append(
                    &MeshData::cylinder(0.32 * (1.0 - t * 0.4), d.length() + 0.15, 5, bone),
                    Mat4::from_rotation_translation(rot, prev),
                );
                prev = p;
            }
        }
    }
    // Crâne
    b.append(
        &MeshData::icosphere(2.6, 1, bone).jittered(0.35, rng.next_u32()),
        Mat4::from_scale_rotation_translation(vec3(1.3, 0.9, 1.0), Quat::IDENTITY, vec3(-len * 0.5 - 2.5, 6.0, 0.0)),
    );
    for side in [-1.0f32, 1.0] {
        b.append(
            &MeshData::cone(0.6, 4.5, 5, bone_dark),
            Mat4::from_rotation_translation(
                Quat::from_rotation_x(side * 0.9) * Quat::from_rotation_z(0.4),
                vec3(-len * 0.5 - 2.0, 7.5, side * 1.2),
            ),
        );
    }
    b.build()
}

/// Brasero : trépied + vasque. La flamme est dessinée à part (animée).
pub fn brazier() -> MeshData {
    let mut b = MeshBuilder::new();
    for i in 0..3 {
        let a = i as f32 / 3.0 * TAU;
        let rot = Quat::from_rotation_y(-a) * Quat::from_rotation_z(0.25);
        b.append(
            &MeshData::cylinder(0.05, 1.3, 4, c(pal::IRON)),
            Mat4::from_rotation_translation(rot, vec3(a.cos() * 0.45, 0.0, a.sin() * 0.45)),
        );
    }
    // Vasque : cône renversé
    b.append(
        &MeshData::cone(0.6, 0.55, 8, c(pal::IRON_DARK)),
        Mat4::from_rotation_translation(Quat::from_rotation_x(PI), vec3(0.0, 1.75, 0.0)),
    );
    b.append(&MeshData::cylinder(0.62, 0.08, 8, c(pal::RUST)), Mat4::from_translation(vec3(0.0, 1.72, 0.0)));
    b.build()
}

/// Flamme (deux cônes), base à l'origine.
pub fn flame() -> MeshData {
    let mut b = MeshBuilder::new();
    // Langues de feu autour d'un cœur clair : du rouge à la base vers le jaune
    let tongues = [
        (0.0f32, 0.0f32, 0.30, 0.95, 0xffb040),
        (0.16, 0.05, 0.20, 0.62, 0xff7a20),
        (-0.13, 0.12, 0.19, 0.70, 0xff8a28),
        (0.02, -0.17, 0.21, 0.55, 0xff5a14),
        (-0.10, -0.08, 0.16, 0.80, 0xff9a30),
    ];
    for (i, (x, z, r, h, color)) in tongues.into_iter().enumerate() {
        let lean = Quat::from_rotation_z(-x * 0.9) * Quat::from_rotation_x(z * 0.9);
        let tongue = MeshData::cone(r, h, 6, c(color)).jittered(0.035, 7 + i as u32);
        b.append(&tongue, Mat4::from_rotation_translation(lean, vec3(x, 0.0, z)));
    }
    b.build()
}

/// Bassin de lave (disque plat).
pub fn lava_pool(radius: f32) -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::cylinder(radius, 0.12, 10, c(pal::LAVA)).jittered(0.1, 77), Mat4::IDENTITY);
    b.build()
}

pub fn lava_crust(radius: f32) -> MeshData {
    MeshData::cylinder(radius + 0.5, 0.08, 10, c(0x1f1514)).jittered(0.2, 78)
}

// =============================================================================
// Cibles : yeux démoniaques (l'iris regarde vers +Z)
// =============================================================================

pub fn eye_body() -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::icosphere(0.55, 1, c(0x3a0a0e)), Mat4::IDENTITY);
    // Excroissances / cornes autour de l'œil
    let mut rng = Rng::new(5);
    for i in 0..7 {
        let a = i as f32 / 7.0 * TAU;
        let dir = vec3(a.cos(), a.sin(), -0.35).normalize();
        let rot = Quat::from_rotation_arc(Vec3::Y, dir);
        b.append(
            &MeshData::cone(0.12, rng.range(0.5, 0.8), 4, c(0x2a1d1a)),
            Mat4::from_rotation_translation(rot, dir * 0.45),
        );
    }
    b.build()
}

/// Iris + pupille fendue : à dessiner teinté et lumineux.
pub fn eye_iris() -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(
        &MeshData::icosphere(0.32, 1, Color::WHITE),
        Mat4::from_scale_rotation_translation(vec3(1.0, 1.0, 0.35), Quat::IDENTITY, vec3(0.0, 0.0, 0.46)),
    );
    b.append(&MeshData::cuboid(vec3(0.07, 0.42, 0.06), Color::BLACK), Mat4::from_translation(vec3(0.0, 0.0, 0.57)));
    b.build()
}

// =============================================================================
// Vue à la première personne : canon à main + gantelet (canon vers -Z)
// =============================================================================

pub fn hand_cannon() -> MeshData {
    let iron = c(pal::IRON);
    let dark = c(pal::IRON_DARK);
    let brass = c(pal::BRASS);
    let to_front = |z: f32, y: f32| Mat4::from_rotation_translation(Quat::from_rotation_x(-FRAC_PI_2), vec3(0.0, y, z));
    let mut b = MeshBuilder::new();
    // Boîtier
    b.append(&MeshData::cuboid(vec3(0.11, 0.13, 0.3), iron), Mat4::IDENTITY);
    b.append(&MeshData::cuboid(vec3(0.12, 0.04, 0.24), dark), Mat4::from_translation(vec3(0.0, 0.075, 0.0)));
    // Double canon octogonal
    b.append(&MeshData::cylinder(0.036, 0.36, 8, dark), to_front(-0.13, 0.015));
    b.append(&MeshData::cylinder(0.03, 0.3, 8, dark), to_front(-0.13, -0.05));
    // Bouche évasée et colliers en laiton
    b.append(&MeshData::cylinder(0.05, 0.05, 8, brass), to_front(-0.45, 0.015));
    for z in [-0.22, -0.34] {
        b.append(&MeshData::cuboid(vec3(0.09, 0.13, 0.025), brass), Mat4::from_translation(vec3(0.0, -0.015, z)));
    }
    // Pointes sur le dessus
    for z in [-0.08, 0.0, 0.08] {
        b.append(&MeshData::cone(0.018, 0.07, 4, iron), Mat4::from_translation(vec3(0.0, 0.095, z)));
    }
    // Crosse en cuir
    b.append(
        &MeshData::cuboid(vec3(0.065, 0.17, 0.08), c(pal::LEATHER)),
        Mat4::from_rotation_translation(Quat::from_rotation_x(0.3), vec3(0.0, -0.12, 0.09)),
    );
    // Rivets
    for z in [-0.1, 0.0, 0.1] {
        for x in [-0.057f32, 0.057] {
            b.append(&MeshData::cuboid(Vec3::splat(0.012), brass), Mat4::from_translation(vec3(x, 0.035, z)));
        }
    }
    b.build()
}

/// Runes gravées sur les flancs de l'arme (dessinées lumineuses).
pub fn hand_cannon_runes() -> MeshData {
    let mut b = MeshBuilder::new();
    for x in [-0.0565f32, 0.0565] {
        for (i, z) in [-0.09f32, -0.03, 0.03, 0.09].into_iter().enumerate() {
            let h = if i % 2 == 0 { 0.05 } else { 0.03 };
            b.append(&MeshData::cuboid(vec3(0.004, h, 0.012), c(pal::RUNE)), Mat4::from_translation(vec3(x, -0.01, z)));
        }
        b.append(&MeshData::cuboid(vec3(0.004, 0.006, 0.2), c(pal::RUNE)), Mat4::from_translation(vec3(x, -0.045, 0.0)));
    }
    b.build()
}

/// Gantelet d'armure qui tient l'arme.
pub fn gauntlet() -> MeshData {
    let plate = c(0x6a6672);
    let plate_dark = c(0x45424c);
    let leather = c(pal::LEATHER);
    let mut b = MeshBuilder::new();
    // Poing autour de la crosse
    b.append(&MeshData::cuboid(vec3(0.1, 0.1, 0.11), plate_dark), Mat4::from_translation(vec3(0.0, -0.12, 0.09)));
    b.append(&MeshData::cuboid(vec3(0.11, 0.035, 0.12), plate), Mat4::from_translation(vec3(0.0, -0.065, 0.085)));
    // Avant-bras (vers la caméra, un peu vers le bas)
    let arm_rot = Quat::from_rotation_x(FRAC_PI_2 - 0.25);
    b.append(
        &MeshData::cylinder(0.065, 0.55, 7, plate_dark),
        Mat4::from_rotation_translation(arm_rot, vec3(0.0, -0.14, 0.12)),
    );
    // Plaques superposées
    for (i, t) in [0.08f32, 0.2, 0.32].into_iter().enumerate() {
        let p = vec3(0.0, -0.14 - t * 0.25, 0.12 + t);
        let shade = if i % 2 == 0 { plate } else { plate_dark };
        b.append(
            &MeshData::cuboid(vec3(0.16, 0.13, 0.1), shade),
            Mat4::from_rotation_translation(Quat::from_rotation_x(-0.25), p),
        );
        // Pointe sur chaque plaque
        b.append(
            &MeshData::cone(0.025, 0.09, 4, c(0x5a5860)),
            Mat4::from_rotation_translation(Quat::from_rotation_z(-0.5), p + vec3(0.07, 0.04, 0.0)),
        );
    }
    // Sangles de cuir
    for t in [0.14f32, 0.26] {
        let p = vec3(0.0, -0.14 - t * 0.25, 0.12 + t);
        b.append(
            &MeshData::cuboid(vec3(0.17, 0.03, 0.03), leather),
            Mat4::from_rotation_translation(Quat::from_rotation_x(-0.25), p + vec3(0.0, 0.05, 0.0)),
        );
    }
    b.build()
}

// =============================================================================
// Reliquaire : niche ouverte d'un seul côté (+Z) qui abrite une cible
// =============================================================================

/// Position de la cible dans le repère du reliquaire.
pub const SHRINE_TARGET: Vec3 = Vec3::new(0.0, 1.15, 0.1);

/// Niche de pierre : sol, trois murs, toit à pointes. Ouverture vers +Z.
/// Intérieur : x ∈ [-1, 1], y ∈ [0, 2.2], z ∈ [-1, 1.3].
pub fn shrine() -> MeshData {
    let stone = c(pal::STONE_DARK);
    let trim = c(pal::STONE_LIGHT);
    let mut b = MeshBuilder::new();
    let slab = |b: &mut MeshBuilder, min: Vec3, max: Vec3, color: Color| {
        b.append(&MeshData::cuboid(max - min, color), Mat4::from_translation((min + max) * 0.5));
    };
    slab(&mut b, vec3(-1.3, -0.3, -1.3), vec3(1.3, 0.0, 1.3), trim); // sol
    slab(&mut b, vec3(-1.3, 0.0, -1.3), vec3(1.3, 2.2, -1.0), stone); // fond
    slab(&mut b, vec3(-1.3, 0.0, -1.0), vec3(-1.0, 2.2, 1.3), stone); // côté gauche
    slab(&mut b, vec3(1.0, 0.0, -1.0), vec3(1.3, 2.2, 1.3), stone); // côté droit
    slab(&mut b, vec3(-1.4, 2.2, -1.4), vec3(1.4, 2.5, 1.4), trim); // toit
    // Pointes sur le toit
    for (x, z) in [(-1.1, -1.1), (1.1, -1.1), (-1.1, 1.1), (1.1, 1.1)] {
        b.append(&MeshData::cone(0.16, 0.7, 4, c(pal::IRON)), Mat4::from_translation(vec3(x, 2.5, z)));
    }
    b.build()
}

/// Liseré de runes autour de l'ouverture (dessiné lumineux).
pub fn shrine_runes() -> MeshData {
    let mut b = MeshBuilder::new();
    let rune = c(pal::RUNE);
    for x in [-1.15f32, 1.15] {
        b.append(&MeshData::cuboid(vec3(0.06, 2.0, 0.04), rune), Mat4::from_translation(vec3(x, 1.1, 1.32)));
    }
    b.append(&MeshData::cuboid(vec3(2.36, 0.06, 0.04), rune), Mat4::from_translation(vec3(0.0, 2.3, 1.32)));
    b.build()
}

// =============================================================================
// Ennemis du mode Horde (ils regardent vers -Z, pieds à l'origine)
// =============================================================================

/// Rampant : silhouette voûtée, longs bras griffus, cornes d'os.
pub fn ghoul() -> MeshData {
    let flesh = c(0x4a1c1e);
    let dark = c(0x2a1012);
    let bone = c(pal::BONE);
    let mut b = MeshBuilder::new();
    // Jambes
    for x in [-0.18f32, 0.18] {
        b.append(&MeshData::cylinder(0.09, 0.7, 5, dark), Mat4::from_translation(vec3(x, 0.0, 0.05)));
    }
    // Torse penché en avant
    b.append(
        &MeshData::cuboid(vec3(0.62, 0.62, 0.42), flesh).jittered(0.05, 11),
        Mat4::from_rotation_translation(Quat::from_rotation_x(-0.5), vec3(0.0, 0.98, -0.08)),
    );
    // Colonne d'épines
    for (i, z) in [0.05f32, -0.12, -0.28].into_iter().enumerate() {
        b.append(
            &MeshData::cone(0.06, 0.22, 4, bone),
            Mat4::from_rotation_translation(Quat::from_rotation_x(0.6), vec3(0.0, 1.2 - i as f32 * 0.08, z + 0.2)),
        );
    }
    // Tête et cornes
    b.append(&MeshData::icosphere(0.22, 0, flesh).jittered(0.04, 12), Mat4::from_translation(vec3(0.0, 1.32, -0.38)));
    for x in [-1.0f32, 1.0] {
        b.append(
            &MeshData::cone(0.06, 0.32, 4, bone),
            Mat4::from_rotation_translation(Quat::from_rotation_z(-x * 0.7) * Quat::from_rotation_x(0.4), vec3(x * 0.12, 1.45, -0.34)),
        );
    }
    // Bras qui pendent vers l'avant + griffes
    for x in [-1.0f32, 1.0] {
        b.append(
            &MeshData::cylinder(0.07, 0.8, 5, dark),
            Mat4::from_rotation_translation(Quat::from_rotation_x(-2.6) * Quat::from_rotation_z(x * 0.15), vec3(x * 0.38, 1.15, -0.1)),
        );
        for k in [-0.05f32, 0.05] {
            b.append(
                &MeshData::cone(0.025, 0.18, 3, bone),
                Mat4::from_rotation_translation(Quat::from_rotation_x(-2.2), vec3(x * 0.42 + k, 0.5, -0.55)),
            );
        }
    }
    b.build()
}

/// Yeux brillants du rampant (dessinés lumineux).
pub fn ghoul_eyes() -> MeshData {
    let mut b = MeshBuilder::new();
    for x in [-0.08f32, 0.08] {
        b.append(&MeshData::cuboid(vec3(0.07, 0.04, 0.04), c(0xffd040)), Mat4::from_translation(vec3(x, 1.35, -0.58)));
    }
    b.build()
}

/// Brute : massive, cuirassée de fer rouillé, énormes poings.
pub fn brute() -> MeshData {
    let flesh = c(0x3a1a1a);
    let iron = c(pal::RUST);
    let dark = c(0x24100f);
    let bone = c(pal::BONE);
    let mut b = MeshBuilder::new();
    for x in [-0.35f32, 0.35] {
        b.append(&MeshData::cylinder(0.22, 1.1, 6, dark), Mat4::from_translation(vec3(x, 0.0, 0.0)));
    }
    b.append(&MeshData::cuboid(vec3(1.4, 1.2, 0.95), flesh).jittered(0.08, 21), Mat4::from_translation(vec3(0.0, 1.65, 0.0)));
    b.append(&MeshData::cuboid(vec3(1.5, 0.5, 1.05), iron).jittered(0.05, 22), Mat4::from_translation(vec3(0.0, 1.25, 0.0)));
    // Épaulières à pointes
    for x in [-1.0f32, 1.0] {
        b.append(&MeshData::cuboid(vec3(0.55, 0.35, 0.7), iron), Mat4::from_translation(vec3(x * 0.85, 2.2, 0.0)));
        b.append(&MeshData::cone(0.12, 0.45, 4, bone), Mat4::from_translation(vec3(x * 0.95, 2.35, 0.0)));
        // Bras et poing
        b.append(
            &MeshData::cylinder(0.2, 1.1, 6, flesh),
            Mat4::from_rotation_translation(Quat::from_rotation_x(std::f32::consts::PI) * Quat::from_rotation_z(-x * 0.12), vec3(x * 0.95, 2.1, -0.05)),
        );
        b.append(&MeshData::cuboid(vec3(0.42, 0.42, 0.42), dark).jittered(0.05, 23), Mat4::from_translation(vec3(x * 1.05, 0.85, -0.15)));
    }
    // Tête basse et grandes cornes
    b.append(&MeshData::icosphere(0.32, 0, flesh).jittered(0.05, 24), Mat4::from_translation(vec3(0.0, 2.35, -0.35)));
    for x in [-1.0f32, 1.0] {
        b.append(
            &MeshData::cone(0.1, 0.7, 5, bone),
            Mat4::from_rotation_translation(Quat::from_rotation_z(-x * 1.1) * Quat::from_rotation_x(-0.3), vec3(x * 0.25, 2.5, -0.35)),
        );
    }
    b.build()
}

pub fn brute_eyes() -> MeshData {
    let mut b = MeshBuilder::new();
    for x in [-0.12f32, 0.12] {
        b.append(&MeshData::cuboid(vec3(0.1, 0.05, 0.05), c(0xff5a1f)), Mat4::from_translation(vec3(x, 2.4, -0.64)));
    }
    b.build()
}

/// Lame circulaire de rayon 1, d'axe Z : acier et dents. Renvoie (acier, tranchant incandescent).
pub fn saw_blade() -> (MeshData, MeshData) {
    let flat = Mat4::from_rotation_x(FRAC_PI_2);
    let (mut body, mut edge) = (MeshBuilder::new(), MeshBuilder::new());
    body.append(&MeshData::cylinder(0.80, 0.09, 24, c(pal::IRON)), flat * Mat4::from_translation(Vec3::Y * -0.045));
    body.append(&MeshData::cylinder(0.26, 0.24, 8, c(pal::BRASS)), flat * Mat4::from_translation(Vec3::Y * -0.12));
    edge.append(&MeshData::cylinder(0.84, 0.05, 24, c(0xff3a18)), flat * Mat4::from_translation(Vec3::Y * -0.025));
    for i in 0..14 {
        let a = i as f32 / 14.0 * std::f32::consts::TAU;
        let out = vec3(a.cos(), a.sin(), 0.0);
        // Dents couchées dans le sens de rotation
        let tip = (out + vec3(-a.sin(), a.cos(), 0.0) * 0.7).normalize();
        let rot = Quat::from_rotation_arc(Vec3::Y, tip);
        let t = Mat4::from_scale_rotation_translation(vec3(1.0, 1.0, 1.0), rot, out * 0.76);
        body.append(&MeshData::cone(0.11, 0.30, 4, c(pal::IRON_DARK)), t);
    }
    (body.build(), edge.build())
}

/// Fantôme du record : une silhouette encapuchonnée, pieds à l'origine, face à -Z.
pub fn specter() -> MeshData {
    let mut b = MeshBuilder::new();
    let veil = c(0x7ad8ff);
    b.append(&MeshData::cone(0.42, 1.5, 7, veil).jittered(0.03, 3), Mat4::IDENTITY);
    b.append(&MeshData::icosphere(0.2, 1, veil), Mat4::from_translation(vec3(0.0, 1.5, -0.02)));
    b.append(&MeshData::cone(0.29, 0.5, 7, c(0x4aa8e0)), Mat4::from_translation(vec3(0.0, 1.5, 0.05)));
    for x in [-0.07, 0.07] {
        b.append(&MeshData::cuboid(vec3(0.05, 0.03, 0.04), Color::WHITE), Mat4::from_translation(vec3(x, 1.52, -0.2)));
    }
    b.build()
}

/// Pavé unité d'une plateforme mobile (acier) et d'une dalle fragile (pierre fendue).
pub fn trap_blocks() -> (MeshData, MeshData) {
    let steel = dress(MeshData::cuboid(Vec3::ONE, c(pal::IRON)), STEEL);
    let stone = MeshData::cuboid(Vec3::ONE, c(0x8a7a6a)).with_surface(MASONRY);
    (steel, stone)
}

/// Âme qui soigne (orbe + couronne de pointes).
pub fn soul_orb() -> MeshData {
    let mut b = MeshBuilder::new();
    b.append(&MeshData::icosphere(0.25, 1, Color::WHITE), Mat4::IDENTITY);
    for i in 0..6 {
        let a = i as f32 / 6.0 * std::f32::consts::TAU;
        let dir = vec3(a.cos(), 0.0, a.sin());
        b.append(&MeshData::cone(0.05, 0.25, 3, Color::WHITE), Mat4::from_rotation_translation(Quat::from_rotation_arc(Vec3::Y, dir), dir * 0.22));
    }
    b.build()
}
