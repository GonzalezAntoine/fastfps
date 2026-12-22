//! « Le Calvaire » : parcours de ruines flottantes au-dessus d'une mer de lave.
//!
//! Le joueur avance vers -Z. Chaque section exige une mécanique, et chacune des 8 cibles
//! est cachée dans un reliquaire visible seulement depuis un endroit difficile d'accès.
//!
//! Repères de hauteur (dessus des plateformes) :
//! départ 0 → brèches 0/0.5 → couloir de wall run → palier -1.5 → cheminée → belvédère 7.5
//! → crypte 2 → glissade -4 → -9 → tremplin → flèche 2 … 10.8.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use fastfps_engine::noise::Rng;
use fastfps_engine::prelude::*;

use crate::level::{Builder, JumpPad, Level, Mood, TAG_PROP};
use crate::assets::{self, ModelId};
use crate::models::{self, pal};

/// Pavé défini par deux coins opposés.
fn slab(b: &mut Builder, a: Vec3, c: Vec3, color: u32) {
    let (min, max) = (a.min(c), a.max(c));
    let data = MeshData::cuboid(max - min, Color::hex(color));
    b.solid_new(&data, Mat4::from_translation((min + max) * 0.5));
}

/// Plateforme : rectangle (x0..x1, z0..z1), dessus à `top`, épaisseur `thick`.
fn plat(b: &mut Builder, x: (f32, f32), z: (f32, f32), top: f32, thick: f32) {
    slab(b, vec3(x.0, top - thick, z.0), vec3(x.1, top, z.1), pal::STONE);
    // Liseré clair sur le dessus : les bords se lisent mieux au-dessus du vide.
    let (x0, x1) = (x.0.min(x.1), x.0.max(x.1));
    let (z0, z1) = (z.0.min(z.1), z.0.max(z.1));
    slab(b, vec3(x0 + 0.15, top, z0 + 0.15), vec3(x1 - 0.15, top + 0.04, z1 - 0.15), pal::STONE_LIGHT);
}

struct Shrines {
    data: MeshData,
    mesh: MeshId,
    runes: MeshId,
}

impl Shrines {
    /// Pose un reliquaire et renvoie la position de sa cible.
    fn place(&self, b: &mut Builder, origin: Vec3, rot: Quat) -> Vec3 {
        let t = Mat4::from_rotation_translation(rot, origin);
        b.solid(self.mesh, &self.data, t);
        b.decor(self.runes, t, 0.9, 0);
        t.transform_point3(models::SHRINE_TARGET)
    }
}

pub fn build(ctx: Option<&mut Context>, world: &mut CollisionWorld) -> Level {
    let mut b = Builder { ctx, world, props: Vec::new() };
    let mut rng = Rng::new(666);

    let shrines = {
        let Model { body: data, glow } = assets::load(ModelId::Shrine);
        let mesh = b.mesh(&data);
        let runes = b.mesh(&glow);
        Shrines { data, mesh, runes }
    };
    let face_pos_x = Quat::from_rotation_y(FRAC_PI_2); // ouverture vers +X
    let face_neg_x = Quat::from_rotation_y(-FRAC_PI_2); // ouverture vers -X
    let face_down = Quat::from_rotation_x(FRAC_PI_2); // ouverture vers le bas
    let rune_mesh = |b: &mut Builder, size: Vec3| b.mesh(&MeshData::cuboid(size, Color::hex(pal::RUNE)));

    let mut targets = Vec::new();
    let mut checkpoints = Vec::new();
    let mut hints: Vec<(Vec3, f32, &'static str)> = Vec::new();
    let brazier = assets::load(ModelId::Brazier).body;
    let brazier_mesh = b.mesh(&brazier);
    let brazier_collider = MeshData::cylinder(0.5, 1.9, 6, Color::WHITE);
    let mut checkpoint = |b: &mut Builder, spawn: Vec3, side: f32| {
        let base = spawn + Vec3::new(side, 0.0, 0.0);
        b.world.add_mesh(&brazier_collider, Mat4::from_translation(base), TAG_PROP);
        b.decor(brazier_mesh, Mat4::from_translation(base), 0.0, 0);
        checkpoints.push((spawn, base + Vec3::Y * 1.75));
    };

    // =========================================================================
    // 0. Départ + tour d'escalade (cible 1)
    // =========================================================================
    plat(&mut b, (-8.0, 8.0), (-8.0, 8.0), 0.0, 3.0);
    slab(&mut b, vec3(-6.5, 0.0, 3.0), vec3(-3.5, 2.2, 6.0), pal::STONE_LIGHT);
    slab(&mut b, vec3(-6.5, 0.0, 0.0), vec3(-3.5, 4.4, 3.0), pal::STONE);
    slab(&mut b, vec3(-6.5, 0.0, -6.0), vec3(-3.5, 6.6, 0.0), pal::STONE_DARK);
    targets.push(shrines.place(&mut b, vec3(-5.0, 6.6, -4.6), Quat::IDENTITY));
    let spawn = vec3(0.0, 0.05, 5.0);
    checkpoint(&mut b, spawn, 3.5);
    hints.push((vec3(0.0, 0.0, 1.0), 9.0, "8 cibles sont cachees. Escalade la tour : saute et pousse contre le rebord."));

    // =========================================================================
    // 1. Les brèches : sauts de plus en plus longs (cible 2 : plateforme latérale)
    // =========================================================================
    plat(&mut b, (-2.5, 2.5), (-11.5, -16.5), 0.0, 2.0);
    plat(&mut b, (-2.0, 2.0), (-21.0, -25.0), 0.0, 2.0);
    plat(&mut b, (8.0, 13.0), (-22.0, -30.0), 0.5, 2.0);
    targets.push(shrines.place(&mut b, vec3(9.3, 0.5, -27.0), face_pos_x));
    plat(&mut b, (-2.0, 2.0), (-31.0, -35.0), 0.5, 2.0);
    plat(&mut b, (-3.0, 3.0), (-43.0, -49.0), 0.0, 3.0);
    checkpoint(&mut b, vec3(0.0, 0.05, -45.0), 2.3);
    hints.push((vec3(0.0, 0.0, -23.0), 6.0, "Une cible se cache sur la plateforme de droite : prends ton elan et dash ({dash})."));
    hints.push((vec3(0.0, 0.5, -33.0), 3.0, "Le prochain saut est long : double saut ({jump} en l'air)."));

    // =========================================================================
    // 2. Le couloir : wall run au-dessus du vide (cible 3 : en haut du mur droit)
    // =========================================================================
    slab(&mut b, vec3(-3.5, -8.0, -50.0), vec3(-2.5, 7.0, -71.0), pal::STONE_DARK);
    slab(&mut b, vec3(2.5, -8.0, -50.0), vec3(3.5, 7.0, -71.0), pal::STONE_DARK);
    let strip = rune_mesh(&mut b, vec3(0.05, 0.18, 21.0));
    for x in [-2.47, 2.47] {
        for y in [2.0, 4.5] {
            b.decor(strip, Mat4::from_translation(vec3(x, y, -60.5)), 0.95, 0);
        }
    }
    targets.push(shrines.place(&mut b, vec3(3.8, 7.0, -60.0), face_neg_x));
    hints.push((vec3(0.0, 0.0, -46.0), 3.5, "Couloir : cours le long d'un mur (wall run), puis saute vers l'autre mur."));

    // =========================================================================
    // 3. La cheminée : wall jumps jusqu'au belvédère (cible 4)
    // =========================================================================
    plat(&mut b, (-4.0, 4.0), (-71.0, -84.0), -1.5, 2.0);
    checkpoint(&mut b, vec3(0.0, -1.45, -74.0), 3.0);
    slab(&mut b, vec3(-2.6, -1.5, -79.0), vec3(-1.6, 7.5, -84.0), pal::OBSIDIAN);
    slab(&mut b, vec3(1.6, -1.5, -79.0), vec3(2.6, 7.5, -84.0), pal::OBSIDIAN);
    slab(&mut b, vec3(-2.6, -1.5, -84.0), vec3(2.6, 7.5, -85.0), pal::OBSIDIAN);
    plat(&mut b, (-4.0, 4.0), (-85.0, -93.0), 7.5, 9.0);
    targets.push(shrines.place(&mut b, vec3(0.0, 7.5, -91.5), Quat::IDENTITY));
    checkpoint(&mut b, vec3(0.0, 7.55, -87.5), 3.0);
    hints.push((vec3(0.0, -1.5, -76.0), 4.0, "Cheminee : rebondis d'un mur a l'autre avec {jump} pour monter."));

    // =========================================================================
    // 4. La crypte scellée : on entre au flash (cible 5)
    // =========================================================================
    plat(&mut b, (-6.0, 6.0), (-100.0, -114.0), 2.0, 2.0);
    let crypt = pal::STONE_DARK;
    slab(&mut b, vec3(-3.0, 2.0, -105.5), vec3(3.0, 5.0, -106.0), crypt); // façade
    slab(&mut b, vec3(-3.0, 2.0, -112.0), vec3(3.0, 5.0, -112.5), crypt); // fond
    slab(&mut b, vec3(-3.0, 2.0, -106.0), vec3(-2.5, 5.0, -112.0), crypt);
    slab(&mut b, vec3(2.5, 2.0, -106.0), vec3(3.0, 5.0, -112.0), crypt);
    slab(&mut b, vec3(-3.2, 5.0, -105.3), vec3(3.2, 5.5, -112.7), pal::STONE_LIGHT); // toit
    // Runes sur la façade : un indice
    let glyph = rune_mesh(&mut b, vec3(0.12, 1.8, 0.05));
    for x in [-1.2f32, 0.0, 1.2] {
        b.decor(glyph, Mat4::from_rotation_translation(Quat::from_rotation_z(x * 0.4), vec3(x, 3.5, -105.47)), 0.95, 0);
    }
    targets.push(vec3(0.0, 3.2, -109.0));
    hints.push((vec3(0.0, 2.0, -102.0), 4.5, "Une crypte sans porte... Flash ({flash}) a travers la facade, puis ressors de la meme facon."));

    // =========================================================================
    // 5. La glissade : rampe puis tunnel bas (cible 6 : sous la plateforme suivante)
    // =========================================================================
    plat(&mut b, (-5.0, 5.0), (-114.0, -122.0), -4.0, 2.0);
    checkpoint(&mut b, vec3(0.0, -3.95, -117.0), 3.4);
    let ramp = MeshData::ramp(vec3(10.0, 5.0, 20.0), Color::hex(pal::STONE));
    b.solid_new(&ramp, Mat4::from_rotation_translation(Quat::from_rotation_y(PI), vec3(0.0, -6.5, -132.0)));
    plat(&mut b, (-3.0, 3.0), (-142.0, -160.0), -9.0, 3.0); // sol du tunnel
    slab(&mut b, vec3(-3.0, -9.0, -142.0), vec3(-2.5, -7.7, -160.0), pal::STONE_DARK);
    slab(&mut b, vec3(2.5, -9.0, -142.0), vec3(3.0, -7.7, -160.0), pal::STONE_DARK);
    slab(&mut b, vec3(-3.0, -7.7, -142.0), vec3(3.0, -6.7, -160.0), pal::STONE_DARK); // plafond à 1.3 m
    slab(&mut b, vec3(-5.0, -7.7, -142.0), vec3(5.0, 4.0, -143.0), pal::STONE_DARK); // façade : pas de passage par-dessus
    let lintel = rune_mesh(&mut b, vec3(6.0, 0.12, 0.05));
    b.decor(lintel, Mat4::from_translation(vec3(0.0, -7.4, -141.97)), 0.95, 0);
    plat(&mut b, (-5.0, 5.0), (-160.0, -168.0), -9.0, 3.0); // piste d'élan
    hints.push((vec3(0.0, -4.0, -119.0), 3.5, "Le tunnel est trop bas : cours puis {crouch} pour glisser dessous."));

    plat(&mut b, (-5.0, 5.0), (-176.0, -184.0), -9.0, 2.0);
    checkpoint(&mut b, vec3(0.0, -8.95, -177.5), 3.4);
    targets.push(shrines.place(&mut b, vec3(0.0, -12.3, -181.0), face_down));
    hints.push((vec3(0.0, -9.0, -177.5), 3.0, "Une cible est cachee SOUS cette plateforme : saute dans le vide et vise vers le haut !"));

    // Tremplin vers la flèche
    let pad = assets::load(ModelId::Pad);
    let pad_mesh = b.mesh(&pad.body);
    let pad_glow = b.mesh(&pad.glow);
    let pad_pos = vec3(0.0, -9.0, -182.0);
    b.world.add_mesh(&MeshData::cylinder(1.4, 0.2, 10, Color::WHITE), Mat4::from_translation(pad_pos), TAG_PROP);
    b.decor(pad_mesh, Mat4::from_translation(pad_pos), 0.0, 0);
    let pads = vec![JumpPad { position: pad_pos + Vec3::Y * 0.25, radius: 1.3, launch: vec3(0.0, 23.0, -8.0) }];

    // =========================================================================
    // 6. La flèche : escalade jusqu'au sommet (cibles 7 et 8)
    // =========================================================================
    plat(&mut b, (-4.0, 4.0), (-190.0, -198.0), 2.0, 3.0);
    checkpoint(&mut b, vec3(0.0, 2.05, -192.0), 3.0);
    slab(&mut b, vec3(-2.0, -6.0, -198.0), vec3(2.0, 4.2, -201.0), pal::STONE_LIGHT);
    slab(&mut b, vec3(-2.0, -6.0, -201.0), vec3(2.0, 6.4, -204.0), pal::STONE);
    slab(&mut b, vec3(-2.0, -6.0, -204.0), vec3(2.0, 8.6, -207.0), pal::STONE_LIGHT);
    plat(&mut b, (-3.0, 3.0), (-207.0, -213.0), 10.8, 16.8);
    targets.push(shrines.place(&mut b, vec3(0.0, 10.8, -211.5), Quat::IDENTITY));
    // Pilier isolé, qui monte de la lave
    slab(&mut b, vec3(11.0, -30.0, -207.0), vec3(17.0, 10.8, -213.0), pal::OBSIDIAN);
    targets.push(shrines.place(&mut b, vec3(12.3, 10.8, -210.0), face_pos_x));
    hints.push((vec3(0.0, 2.0, -193.0), 4.0, "Grimpe la fleche. La derniere cible est sur le pilier isole : saut, double saut, dash !"));

    // =========================================================================
    // Décor : mer de lave, îlots de croûte, aiguilles, épée colossale
    // =========================================================================
    let sea = b.mesh(&MeshData::plane(vec2(1200.0, 1200.0), Color::hex(pal::LAVA)));
    b.decor(sea, Mat4::from_translation(vec3(0.0, -30.0, -110.0)), 1.0, 0);
    let crusts: Vec<MeshId> = (0..3).map(|i| b.mesh(&models::lava_crust(3.0 + i as f32))).collect();
    for i in 0..60 {
        let p = vec3(rng.range(-120.0, 120.0), -29.95, rng.range(60.0, -300.0));
        let t = Mat4::from_scale_rotation_translation(Vec3::splat(rng.range(0.6, 2.5)), Quat::from_rotation_y(rng.range(0.0, TAU)), p);
        b.decor(crusts[i % 3], t, 0.0, 1);
    }
    let spires: Vec<MeshId> = (0..3).map(|i| b.mesh(&models::spire(80 + i))).collect();
    for i in 0..45 {
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        let x = side * rng.range(24.0, 110.0);
        let z = rng.range(40.0, -280.0);
        let (r, h) = (rng.range(3.0, 8.0), rng.range(25.0, 70.0));
        let rot = Quat::from_euler(EulerRot::YXZ, rng.range(0.0, TAU), rng.range(-0.12, 0.12), rng.range(-0.12, 0.12));
        b.decor(spires[i % 3], Mat4::from_scale_rotation_translation(vec3(r, h, r), rot, vec3(x, -32.0, z)), 0.0, 0);
    }
    let sword = b.mesh(&assets::load(ModelId::Sword).body);
    for (x, z, yaw, tilt) in [(-45.0, -150.0, 0.4, 0.2), (52.0, -60.0, 2.0, -0.15), (-30.0, -260.0, 1.1, 0.1)] {
        let rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_z(tilt);
        b.decor(sword, Mat4::from_scale_rotation_translation(Vec3::splat(1.6), rot, vec3(x, -34.0, z)), 0.0, 0);
    }

    let flame_mesh = b.mesh(&models::flame());
    Level {
        mood: Mood::Lava,
        traps: Default::default(),
        gates: Vec::new(),
        route: Vec::new(),
        props: b.props,
        checkpoints,
        kill_y: -22.0,
        spawn_yaw: 0.0,
        hints,
        target_bob: 0.12,
        kill_boxes: Vec::new(),
        spawn_points: Vec::new(),
        pads,
        pad_glow,
        braziers: Vec::new(),
        flame_mesh,
        lava: Vec::new(),
        spawn,
        target_spots: targets,
    }
}

/// Le parcours est-il faisable ? Voir `challenge_tests.rs`.
#[cfg(test)]
#[path = "challenge_tests.rs"]
mod tests;
