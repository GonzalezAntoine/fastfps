//! Cartes créées par le joueur : objets, fichier `.map`, conversion en niveau jouable.
//!
//! Format texte (une ligne par objet), dans `<données>/maps/<nom>.map` :
//! ```text
//! name=Ma carte
//! spawn=x y z yaw
//! obj=bloc x y z sx sy sz rotation materiau
//! ```

use std::f32::consts::FRAC_PI_2;
use std::fmt::Write as _;
use std::path::PathBuf;

use fastfps_engine::prelude::*;

use crate::level::{JumpPad, Level, Mood, Prop, TAG_PROP};
use crate::assets::{self, ModelId};
use crate::models::{self, pal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Block,
    Ramp,
    Pillar,
    Lava,
    Target,
    Shrine,
    Pad,
    Checkpoint,
    Spawn,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Block,
        Kind::Ramp,
        Kind::Pillar,
        Kind::Lava,
        Kind::Target,
        Kind::Shrine,
        Kind::Pad,
        Kind::Checkpoint,
        Kind::Spawn,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Block => "Bloc / mur",
            Kind::Ramp => "Rampe",
            Kind::Pillar => "Pilier",
            Kind::Lava => "Lave",
            Kind::Target => "Cible",
            Kind::Shrine => "Reliquaire",
            Kind::Pad => "Tremplin",
            Kind::Checkpoint => "Checkpoint",
            Kind::Spawn => "Depart",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Kind::Block => "bloc",
            Kind::Ramp => "rampe",
            Kind::Pillar => "pilier",
            Kind::Lava => "lave",
            Kind::Target => "cible",
            Kind::Shrine => "reliquaire",
            Kind::Pad => "tremplin",
            Kind::Checkpoint => "checkpoint",
            Kind::Spawn => "depart",
        }
    }

    /// Objets dont on choisit la taille.
    pub fn sizable(self) -> bool {
        matches!(self, Kind::Block | Kind::Ramp | Kind::Pillar | Kind::Lava)
    }

    pub fn default_size(self) -> Vec3 {
        match self {
            Kind::Block => vec3(4.0, 1.0, 4.0),
            Kind::Ramp => vec3(4.0, 2.0, 6.0),
            Kind::Pillar => vec3(1.5, 4.0, 1.5),
            Kind::Lava => vec3(4.0, 0.5, 4.0),
            _ => Vec3::ONE,
        }
    }
}

/// (nom, couleur, émissif)
pub const MATERIALS: [(&str, u32, f32); 7] = [
    ("Pierre", pal::STONE, 0.0),
    ("Pierre claire", pal::STONE_LIGHT, 0.0),
    ("Pierre sombre", pal::STONE_DARK, 0.0),
    ("Obsidienne", pal::OBSIDIAN, 0.0),
    ("Rouille", pal::RUST, 0.0),
    ("Os", pal::BONE, 0.0),
    ("Runes", pal::RUNE, 0.9),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    pub kind: Kind,
    /// Centre de la boîte englobante.
    pub center: Vec3,
    /// Taille (seulement pour les objets « sizable »).
    pub size: Vec3,
    /// Rotation en quarts de tour autour de Y.
    pub rot: u8,
    pub material: u8,
}

impl Object {
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(self.rot as f32 * FRAC_PI_2)
    }

    /// Demi-dimensions de la boîte englobante (en tenant compte de la rotation).
    pub fn half_extents(&self) -> Vec3 {
        half_extents(self.kind, self.size, self.rot)
    }

    pub fn aabb(&self) -> Aabb {
        Aabb::from_center_half_extents(self.center, self.half_extents())
    }

    /// Point d'ancrage du modèle (base des piliers, sol des reliquaires…).
    pub fn origin(&self) -> Vec3 {
        let h = self.half_extents();
        match self.kind {
            Kind::Pillar | Kind::Pad | Kind::Checkpoint => self.center - Vec3::Y * h.y,
            Kind::Shrine => self.center - Vec3::Y * 1.3,
            _ => self.center,
        }
    }

    /// Matrice du modèle.
    pub fn transform(&self) -> Mat4 {
        match self.kind {
            Kind::Block | Kind::Lava | Kind::Ramp => {
                Mat4::from_scale_rotation_translation(self.size, self.rotation(), self.center)
            }
            Kind::Pillar => Mat4::from_scale_rotation_translation(self.size, self.rotation(), self.origin()),
            _ => Mat4::from_rotation_translation(self.rotation(), self.origin()),
        }
    }

    /// Position de la cible portée par l'objet (cible, reliquaire).
    pub fn target_position(&self) -> Option<Vec3> {
        match self.kind {
            Kind::Target => Some(self.center),
            Kind::Shrine => Some(self.transform().transform_point3(models::SHRINE_TARGET)),
            _ => None,
        }
    }

    pub fn color(&self) -> (Color, f32) {
        if self.kind == Kind::Lava {
            return (Color::hex(pal::LAVA), 1.0);
        }
        let (_, hex, emissive) = MATERIALS[(self.material as usize).min(MATERIALS.len() - 1)];
        (Color::hex(hex), emissive)
    }
}

/// Demi-dimensions d'un objet (utile aussi pour l'aperçu de l'éditeur).
pub fn half_extents(kind: Kind, size: Vec3, rot: u8) -> Vec3 {
    let h = match kind {
        Kind::Target => Vec3::splat(0.6),
        Kind::Shrine => vec3(1.4, 1.6, 1.4),
        Kind::Pad => vec3(1.4, 0.15, 1.4),
        Kind::Checkpoint => vec3(0.7, 1.0, 0.7),
        Kind::Spawn => vec3(0.4, 0.9, 0.4),
        _ => size * 0.5,
    };
    if rot % 2 == 1 { vec3(h.z, h.y, h.x) } else { h }
}

#[derive(Clone, Debug)]
pub struct MapData {
    pub name: String,
    pub spawn: Vec3,
    pub spawn_yaw: f32,
    pub objects: Vec<Object>,
}

impl MapData {
    /// Carte vide : une plateforme de départ au-dessus de la lave.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            spawn: vec3(0.0, 0.05, 3.0),
            spawn_yaw: 0.0,
            objects: vec![Object {
                kind: Kind::Block,
                center: vec3(0.0, -0.5, 0.0),
                size: vec3(10.0, 1.0, 10.0),
                rot: 0,
                material: 1,
            }],
        }
    }

    pub fn file_name(&self) -> String {
        file_name_for(&self.name)
    }

    pub fn target_count(&self) -> usize {
        self.objects.iter().filter(|o| o.target_position().is_some()).count()
    }

    pub fn to_text(&self) -> String {
        let mut out = String::from("# Carte FastFPS\n");
        let _ = writeln!(out, "name={}", self.name);
        let s = self.spawn;
        let _ = writeln!(out, "spawn={} {} {} {}", s.x, s.y, s.z, self.spawn_yaw);
        for o in &self.objects {
            let _ = writeln!(
                out,
                "obj={} {} {} {} {} {} {} {} {}",
                o.kind.key(),
                o.center.x,
                o.center.y,
                o.center.z,
                o.size.x,
                o.size.y,
                o.size.z,
                o.rot,
                o.material
            );
        }
        out
    }

    pub fn from_text(text: &str) -> Option<Self> {
        let mut map = MapData { name: String::new(), spawn: Vec3::ZERO, spawn_yaw: 0.0, objects: Vec::new() };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let nums: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            match k.trim() {
                "name" => map.name = v.trim().to_string(),
                "spawn" if nums.len() >= 4 => {
                    map.spawn = vec3(nums[0], nums[1], nums[2]);
                    map.spawn_yaw = nums[3];
                }
                "obj" => {
                    let kind_key = v.split_whitespace().next().unwrap_or("");
                    let Some(kind) = Kind::ALL.iter().copied().find(|k| k.key() == kind_key) else { continue };
                    if nums.len() >= 8 {
                        map.objects.push(Object {
                            kind,
                            center: vec3(nums[0], nums[1], nums[2]),
                            size: vec3(nums[3], nums[4], nums[5]).max(Vec3::splat(0.1)),
                            rot: (nums[6] as u8) % 4,
                            material: nums[7] as u8,
                        });
                    }
                }
                _ => {}
            }
        }
        (!map.name.is_empty()).then_some(map)
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(maps_dir())?;
        std::fs::write(maps_dir().join(format!("{}.map", self.file_name())), self.to_text())
    }

    pub fn load(file: &str) -> Option<Self> {
        let text = std::fs::read_to_string(maps_dir().join(format!("{file}.map"))).ok()?;
        Self::from_text(&text)
    }
}

/// Petite carte d'exemple (montre tous les types d'objets).
pub fn demo_map() -> MapData {
    let o = |kind, center: Vec3, size: Vec3, rot, material| Object { kind, center, size, rot, material };
    let mut map = MapData::new("Exemple");
    map.objects.extend([
        // Couloir de lave avec deux murs à longer
        o(Kind::Block, vec3(0.0, -0.5, -12.0), vec3(4.0, 1.0, 6.0), 0, 0),
        o(Kind::Lava, vec3(0.0, -0.25, -18.0), vec3(4.0, 0.5, 6.0), 0, 0),
        o(Kind::Block, vec3(-2.5, 1.5, -18.0), vec3(1.0, 5.0, 10.0), 0, 2),
        o(Kind::Block, vec3(2.5, 1.5, -18.0), vec3(1.0, 5.0, 10.0), 0, 2),
        o(Kind::Block, vec3(0.0, -0.5, -24.0), vec3(6.0, 1.0, 6.0), 0, 1),
        o(Kind::Checkpoint, vec3(2.0, 1.0, -24.0), Vec3::ONE, 0, 0),
        // Rampe vers une tour, reliquaire au sommet
        o(Kind::Ramp, vec3(0.0, 1.0, -30.0), vec3(4.0, 2.0, 6.0), 0, 4),
        o(Kind::Block, vec3(0.0, 0.5, -36.0), vec3(6.0, 3.0, 6.0), 0, 0),
        o(Kind::Shrine, vec3(0.0, 3.6, -37.6), Vec3::ONE, 0, 0),
        o(Kind::Pillar, vec3(-4.0, 1.0, -36.0), vec3(1.5, 5.0, 1.5), 0, 5),
        o(Kind::Pillar, vec3(4.0, 1.0, -36.0), vec3(1.5, 5.0, 1.5), 0, 5),
        // Tremplin vers une cible en hauteur
        o(Kind::Block, vec3(10.0, -0.5, -24.0), vec3(6.0, 1.0, 6.0), 0, 3),
        o(Kind::Pad, vec3(10.0, 0.15, -24.0), Vec3::ONE, 0, 0),
        o(Kind::Target, vec3(10.0, 9.0, -27.0), Vec3::ONE, 0, 0),
        o(Kind::Block, vec3(10.0, 5.6, -31.0), vec3(4.0, 0.4, 4.0), 0, 6),
    ]);
    map
}

fn maps_dir() -> PathBuf {
    crate::data_dir().join("maps")
}

/// Nom de fichier sûr (lettres, chiffres, tirets).
pub fn file_name_for(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    if s.is_empty() { "carte".into() } else { s }
}

/// Carte listée dans le menu.
pub struct MapInfo {
    pub file: String,
    pub name: String,
    pub objects: usize,
    pub targets: usize,
}

/// Cartes enregistrées, de la plus récemment modifiée à la plus ancienne.
pub fn list() -> Vec<MapInfo> {
    let Ok(entries) = std::fs::read_dir(maps_dir()) else { return Vec::new() };
    let mut maps: Vec<(std::time::SystemTime, MapInfo)> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "map"))
        .filter_map(|e| {
            let file = e.path().file_stem()?.to_string_lossy().to_string();
            let modified = e.metadata().and_then(|m| m.modified()).ok()?;
            let map = MapData::load(&file)?;
            Some((
                modified,
                MapInfo { file, name: map.name.clone(), objects: map.objects.len(), targets: map.target_count() },
            ))
        })
        .collect();
    maps.sort_by(|a, b| b.0.cmp(&a.0));
    maps.into_iter().map(|(_, m)| m).collect()
}

pub fn delete(file: &str) {
    let _ = std::fs::remove_file(maps_dir().join(format!("{file}.map")));
    let _ = std::fs::remove_file(crate::data_dir().join(format!("records_{file}.cfg")));
    let _ = std::fs::remove_file(crate::data_dir().join(format!("records_{file}.ghost")));
}

/// Premier nom libre : « Carte 1 », « Carte 2 »…
pub fn new_name() -> String {
    let existing: Vec<String> = list().into_iter().map(|m| m.file).collect();
    (1..)
        .map(|i| format!("Carte {i}"))
        .find(|n| !existing.contains(&file_name_for(n)))
        .unwrap_or_else(|| "Carte".into())
}

// =============================================================================
// Meshes partagés (pas de nouveau mesh GPU par objet : tout est mis à l'échelle)
// =============================================================================

pub struct Kit {
    pub cube: (MeshData, MeshId),
    pub lava: (MeshData, MeshId),
    pub ramp: (MeshData, MeshId),
    pub cylinder: (MeshData, MeshId),
    pub shrine: (MeshData, MeshId),
    pub shrine_runes: MeshId,
    pub pad: (MeshData, MeshId),
    pub pad_glow: MeshId,
    pub brazier: MeshId,
    pub flame: MeshId,
    pub sea: MeshId,
}

impl Kit {
    pub fn new(mut ctx: Option<&mut Context>) -> Self {
        let mut mesh = |data: MeshData| {
            let id = match ctx.as_deref_mut() {
                Some(c) => c.create_mesh(&data),
                None => MeshId::NONE,
            };
            (data, id)
        };
        let stone = |m: MeshData| m.with_surface(models::MASONRY);
        let cube = mesh(stone(MeshData::cuboid(Vec3::ONE, Color::WHITE)));
        let ramp = mesh(stone(MeshData::ramp(Vec3::ONE, Color::WHITE)));
        let cylinder = mesh(stone(MeshData::cylinder(0.5, 1.0, 10, Color::WHITE)));
        let melt = Surface::new(1.0, 0.0, Texture::Lava);
        let lava = mesh(MeshData::cuboid(Vec3::ONE, Color::WHITE).with_surface(melt));
        let Model { body, glow } = assets::load(ModelId::Shrine);
        let shrine = mesh(body);
        let shrine_runes = mesh(glow).1;
        let Model { body, glow } = assets::load(ModelId::Pad);
        let pad = mesh(body);
        let pad_glow = mesh(glow).1;
        let brazier = mesh(assets::load(ModelId::Brazier).body).1;
        let flame = mesh(models::dress(models::flame(), models::SMOOTH)).1;
        let sea = mesh(MeshData::plane(vec2(1200.0, 1200.0), Color::hex(pal::LAVA)).with_surface(melt)).1;
        Self { cube, lava, ramp, cylinder, shrine, shrine_runes, pad, pad_glow, brazier, flame, sea }
    }

    /// Mesh unité d'un objet redimensionnable.
    pub fn unit(&self, kind: Kind) -> &(MeshData, MeshId) {
        match kind {
            Kind::Ramp => &self.ramp,
            Kind::Pillar => &self.cylinder,
            Kind::Lava => &self.lava,
            _ => &self.cube,
        }
    }
}

/// Direction « avant » d'un objet tourné (sert aux tremplins).
pub fn forward(rot: u8) -> Vec3 {
    Quat::from_rotation_y(rot as f32 * FRAC_PI_2) * Vec3::NEG_Z
}

/// Transforme une carte en niveau jouable (collisions dans `world`).
pub fn build(map: &MapData, kit: &Kit, world: &mut CollisionWorld) -> Level {
    let mut props = Vec::new();
    let mut targets = Vec::new();
    let mut pads = Vec::new();
    let mut lava = Vec::new();
    let mut kill_boxes = Vec::new();
    // Le départ est le checkpoint 0 (sans brasero visible).
    let mut checkpoints = vec![(map.spawn, map.spawn - Vec3::Y * 1000.0)];
    let mut lowest = map.spawn.y;

    for o in &map.objects {
        let t = o.transform();
        let (tint, emissive) = o.color();
        lowest = lowest.min(o.aabb().min.y);
        match o.kind {
            Kind::Block | Kind::Ramp | Kind::Pillar | Kind::Lava => {
                let (data, mesh) = kit.unit(o.kind);
                world.add_mesh(data, t, TAG_PROP);
                props.push(Prop { mesh: *mesh, transform: t, tint, emissive, detail: 0 });
                if o.kind == Kind::Lava {
                    kill_boxes.push(o.aabb().expanded(0.15));
                    let h = o.half_extents();
                    lava.push((o.center + Vec3::Y * h.y, h.x.max(h.z)));
                }
            }
            Kind::Shrine => {
                world.add_mesh(&kit.shrine.0, t, TAG_PROP);
                props.push(Prop { mesh: kit.shrine.1, transform: t, tint: Color::WHITE, emissive: 0.0, detail: 0 });
                props.push(Prop { mesh: kit.shrine_runes, transform: t, tint: Color::WHITE, emissive: 0.9, detail: 0 });
            }
            Kind::Pad => {
                world.add_mesh(&kit.pad.0, t, TAG_PROP);
                props.push(Prop { mesh: kit.pad.1, transform: t, tint: Color::WHITE, emissive: 0.0, detail: 0 });
                pads.push(JumpPad {
                    position: o.origin() + Vec3::Y * 0.25,
                    radius: 1.3,
                    launch: forward(o.rot) * 6.0 + Vec3::Y * 20.0,
                });
            }
            Kind::Checkpoint => {
                props.push(Prop { mesh: kit.brazier, transform: t, tint: Color::WHITE, emissive: 0.0, detail: 0 });
                checkpoints.push((o.origin() + Vec3::Y * 0.05, o.origin() + Vec3::Y * 1.75));
            }
            Kind::Target | Kind::Spawn => {}
        }
        if let Some(p) = o.target_position() {
            targets.push(p);
        }
    }

    let kill_y = lowest - 12.0;
    props.push(Prop {
        mesh: kit.sea,
        transform: Mat4::from_translation(vec3(map.spawn.x, kill_y - 8.0, map.spawn.z)),
        tint: Color::WHITE,
        emissive: 1.0,
        detail: 0,
    });

    Level {
        mood: Mood::Lava,
        traps: Default::default(),
        gates: Vec::new(),
        route: Vec::new(),
        props,
        checkpoints,
        kill_y,
        spawn_yaw: map.spawn_yaw,
        hints: Vec::new(),
        target_bob: 0.12,
        kill_boxes,
        spawn_points: Vec::new(),
        pads,
        pad_glow: kit.pad_glow,
        braziers: Vec::new(),
        flame_mesh: kit.flame,
        lava,
        spawn: map.spawn,
        target_spots: targets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sauvegarde_et_relecture() {
        let mut map = MapData::new("Mon test !");
        map.objects.push(Object { kind: Kind::Shrine, center: vec3(3.0, 1.6, -4.0), size: Vec3::ONE, rot: 1, material: 0 });
        map.objects.push(Object { kind: Kind::Ramp, center: vec3(0.0, 1.0, -8.0), size: vec3(4.0, 2.0, 6.0), rot: 2, material: 4 });
        let back = MapData::from_text(&map.to_text()).unwrap();
        assert_eq!(back.name, "Mon test !");
        assert_eq!(back.objects, map.objects);
        assert_eq!(back.spawn, map.spawn);
        assert_eq!(map.file_name(), "mon_test__");
        assert_eq!(back.target_count(), 1);
    }

    #[test]
    fn rotation_echange_les_dimensions() {
        let o = Object { kind: Kind::Block, center: Vec3::ZERO, size: vec3(6.0, 1.0, 2.0), rot: 1, material: 0 };
        assert_eq!(o.half_extents(), vec3(1.0, 0.5, 3.0));
        // La boîte de collision correspond à la boîte englobante
        let kit = Kit::new(None);
        let mut w = CollisionWorld::new();
        let map = MapData { name: "x".into(), spawn: Vec3::Y * 5.0, spawn_yaw: 0.0, objects: vec![o] };
        build(&map, &kit, &mut w);
        let hit = w.raycast(&Ray::new(vec3(0.0, 0.0, 10.0), Vec3::NEG_Z), 20.0).unwrap();
        assert!((hit.point.z - 3.0).abs() < 1e-3, "face en z = {}", hit.point.z);
    }

    #[test]
    fn carte_jouable() {
        let kit = Kit::new(None);
        let mut map = MapData::new("t");
        map.objects.push(Object { kind: Kind::Target, center: vec3(0.0, 2.0, -3.0), size: Vec3::ONE, rot: 0, material: 0 });
        map.objects.push(Object { kind: Kind::Checkpoint, center: vec3(2.0, 1.0, 0.0), size: Vec3::ONE, rot: 0, material: 0 });
        map.objects.push(Object { kind: Kind::Lava, center: vec3(-3.0, 0.25, 0.0), size: vec3(2.0, 0.5, 2.0), rot: 0, material: 0 });
        let mut w = CollisionWorld::new();
        let level = build(&map, &kit, &mut w);
        assert_eq!(level.target_spots.len(), 1);
        assert_eq!(level.checkpoints.len(), 2);
        assert_eq!(level.kill_boxes.len(), 1);
        assert!(level.kill_y < -1.0);
        // Le joueur tient debout sur la plateforme de départ
        let mut p = CharacterController::new(map.spawn);
        for _ in 0..60 {
            p.update(&w, MoveInput::default(), 1.0 / 60.0);
        }
        assert!(p.is_grounded() && p.position.y.abs() < 0.05);
    }
}
