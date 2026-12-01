//! Collisions pour FPS low-poly.
//!
//! - Le monde ([`CollisionWorld`]) est une liste de *colliders*, chacun étant un ensemble
//!   de triangles (le plus souvent le mesh visuel lui-même : en low-poly, il est assez simple).
//! - Les gros colliders (terrain) sont découpés en grille pour accélérer les requêtes.
//! - Les colliders peuvent être déplacés (`set_transform`) : cibles mobiles, portes…
//! - Le contrôleur de personnage (déplacements FPS) est dans [`crate::character`],
//!   réexporté ici pour la compatibilité.

use std::collections::HashMap;

use glam::{IVec3, Mat4, Vec3};

pub use crate::character::{CharacterController, MoveEvents, MoveInput, MoveSettings};
use crate::color::Color;
use crate::mesh::MeshData;
use crate::render::Frame;

// =============================================================================
// Primitives géométriques
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn from_center_half_extents(center: Vec3, half: Vec3) -> Self {
        Self { min: center - half, max: center + half }
    }

    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Self {
        let mut a = Self::EMPTY;
        for p in points {
            a.grow(p);
        }
        a
    }

    pub fn grow(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb { min: self.min.min(o.min), max: self.max.max(o.max) }
    }

    pub fn expanded(&self, margin: f32) -> Aabb {
        Aabb { min: self.min - Vec3::splat(margin), max: self.max + Vec3::splat(margin) }
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn half_extents(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    pub fn is_valid(&self) -> bool {
        self.min.cmple(self.max).all()
    }

    pub fn intersects(&self, o: &Aabb) -> bool {
        self.min.cmple(o.max).all() && self.max.cmpge(o.min).all()
    }

    pub fn contains_point(&self, p: Vec3) -> bool {
        self.min.cmple(p).all() && self.max.cmpge(p).all()
    }

    /// Distance d'entrée du rayon dans la boîte (0 si l'origine est dedans).
    pub fn ray_hit(&self, ray: &Ray, max_distance: f32) -> Option<f32> {
        let inv = ray.direction.recip();
        let t1 = (self.min - ray.origin) * inv;
        let t2 = (self.max - ray.origin) * inv;
        let t_min = t1.min(t2).max_element().max(0.0);
        let t_max = t1.max(t2).min_element().min(max_distance);
        (t_min <= t_max).then_some(t_min)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    /// Toujours normalisée.
    pub direction: Vec3,
}

impl Ray {
    pub fn new(origin: Vec3, direction: Vec3) -> Self {
        Self { origin, direction: direction.normalize_or_zero() }
    }

    pub fn at(&self, distance: f32) -> Vec3 {
        self.origin + self.direction * distance
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    pub normal: Vec3,
}

impl Triangle {
    /// `None` si le triangle est dégénéré.
    pub fn new(a: Vec3, b: Vec3, c: Vec3) -> Option<Self> {
        let n = (b - a).cross(c - a);
        let len = n.length();
        (len > 1e-10).then(|| Self { a, b, c, normal: n / len })
    }

    pub fn aabb(&self) -> Aabb {
        Aabb { min: self.a.min(self.b).min(self.c), max: self.a.max(self.b).max(self.c) }
    }

    /// Point du triangle le plus proche de `p` (Ericson, *Real-Time Collision Detection*).
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        let (a, b, c) = (self.a, self.b, self.c);
        let ab = b - a;
        let ac = c - a;
        let ap = p - a;
        let d1 = ab.dot(ap);
        let d2 = ac.dot(ap);
        if d1 <= 0.0 && d2 <= 0.0 {
            return a;
        }
        let bp = p - b;
        let d3 = ab.dot(bp);
        let d4 = ac.dot(bp);
        if d3 >= 0.0 && d4 <= d3 {
            return b;
        }
        let vc = d1 * d4 - d3 * d2;
        if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
            return a + ab * (d1 / (d1 - d3));
        }
        let cp = p - c;
        let d5 = ab.dot(cp);
        let d6 = ac.dot(cp);
        if d6 >= 0.0 && d5 <= d6 {
            return c;
        }
        let vb = d5 * d2 - d1 * d6;
        if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
            return a + ac * (d2 / (d2 - d6));
        }
        let va = d3 * d6 - d5 * d4;
        if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
            return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
        }
        let denom = 1.0 / (va + vb + vc);
        a + ab * (vb * denom) + ac * (vc * denom)
    }

    /// Intersection rayon / triangle (Möller–Trumbore, double face).
    pub fn ray_hit(&self, ray: &Ray) -> Option<f32> {
        let e1 = self.b - self.a;
        let e2 = self.c - self.a;
        let p = ray.direction.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-9 {
            return None;
        }
        let inv = 1.0 / det;
        let s = ray.origin - self.a;
        let u = s.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = ray.direction.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = e2.dot(q) * inv;
        (t > 1e-5).then_some(t)
    }
}

// =============================================================================
// Grille d'accélération (par collider)
// =============================================================================

const GRID_CELL: f32 = 4.0;
const GRID_THRESHOLD: usize = 48;

fn cell_range(aabb: &Aabb) -> (IVec3, IVec3) {
    (
        (aabb.min / GRID_CELL).floor().as_ivec3(),
        (aabb.max / GRID_CELL).floor().as_ivec3(),
    )
}

#[derive(Default)]
struct TriGrid {
    cells: HashMap<IVec3, Vec<u32>>,
}

impl TriGrid {
    fn build(tris: &[Triangle]) -> Self {
        let mut grid = TriGrid::default();
        for (i, t) in tris.iter().enumerate() {
            let (lo, hi) = cell_range(&t.aabb());
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        grid.cells.entry(IVec3::new(x, y, z)).or_default().push(i as u32);
                    }
                }
            }
        }
        grid
    }

    /// Ajoute (avec doublons possibles) les indices des triangles proches de `aabb`.
    fn query(&self, aabb: &Aabb, out: &mut Vec<u32>) {
        let (lo, hi) = cell_range(aabb);
        let ext = (hi - lo + IVec3::ONE).as_i64vec3();
        let volume = ext.x * ext.y * ext.z;
        if volume > self.cells.len() as i64 {
            // Requête plus grande que la grille : on parcourt les cases existantes.
            for (cell, list) in &self.cells {
                if cell.cmpge(lo).all() && cell.cmple(hi).all() {
                    out.extend_from_slice(list);
                }
            }
        } else {
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        if let Some(list) = self.cells.get(&IVec3::new(x, y, z)) {
                            out.extend_from_slice(list);
                        }
                    }
                }
            }
        }
    }
}

// =============================================================================
// Monde de collision
// =============================================================================

struct Collider {
    local: Vec<Triangle>,
    tris: Vec<Triangle>,
    aabb: Aabb,
    grid: Option<TriGrid>,
    enabled: bool,
    user: u64,
}

impl Collider {
    fn set_transform(&mut self, m: Mat4) {
        self.tris = self
            .local
            .iter()
            .filter_map(|t| {
                Triangle::new(m.transform_point3(t.a), m.transform_point3(t.b), m.transform_point3(t.c))
            })
            .collect();
        self.aabb = Aabb::from_points(self.tris.iter().flat_map(|t| [t.a, t.b, t.c]));
        self.grid = (self.tris.len() > GRID_THRESHOLD).then(|| TriGrid::build(&self.tris));
    }
}

/// Identifiant d'un collider. Reste invalide (et sans effet) après `remove`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColliderId {
    index: u32,
    generation: u32,
}

struct Slot {
    generation: u32,
    collider: Option<Collider>,
}

#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub distance: f32,
    pub point: Vec3,
    /// Normale de la face touchée, orientée vers l'origine du rayon.
    pub normal: Vec3,
    /// `true` si le rayon a touché le côté « extérieur » de la face.
    pub front_face: bool,
    pub collider: ColliderId,
    /// Donnée libre associée au collider (type d'objet, index d'entité…).
    pub user: u64,
}

#[derive(Default)]
pub struct CollisionWorld {
    slots: Vec<Slot>,
    free: Vec<u32>,
}

impl CollisionWorld {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute un collider à partir d'un mesh (typiquement le mesh visuel).
    /// `user` est une valeur libre renvoyée dans les [`RayHit`].
    pub fn add_mesh(&mut self, mesh: &MeshData, transform: impl Into<Mat4>, user: u64) -> ColliderId {
        let local = mesh
            .indices
            .chunks_exact(3)
            .filter_map(|t| {
                let p = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
                Triangle::new(p(t[0]), p(t[1]), p(t[2]))
            })
            .collect();
        let mut collider = Collider {
            local,
            tris: Vec::new(),
            aabb: Aabb::EMPTY,
            grid: None,
            enabled: true,
            user,
        };
        collider.set_transform(transform.into());
        self.insert(collider)
    }

    /// Ajoute une boîte alignée sur les axes.
    pub fn add_box(&mut self, center: Vec3, size: Vec3, user: u64) -> ColliderId {
        self.add_mesh(&MeshData::cuboid(size, Color::WHITE), Mat4::from_translation(center), user)
    }

    fn insert(&mut self, collider: Collider) -> ColliderId {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.collider = Some(collider);
            ColliderId { index, generation: slot.generation }
        } else {
            self.slots.push(Slot { generation: 0, collider: Some(collider) });
            ColliderId { index: self.slots.len() as u32 - 1, generation: 0 }
        }
    }

    fn get(&self, id: ColliderId) -> Option<&Collider> {
        self.slots
            .get(id.index as usize)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.collider.as_ref())
    }

    fn get_mut(&mut self, id: ColliderId) -> Option<&mut Collider> {
        self.slots
            .get_mut(id.index as usize)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.collider.as_mut())
    }

    pub fn remove(&mut self, id: ColliderId) -> bool {
        match self.slots.get_mut(id.index as usize) {
            Some(slot) if slot.generation == id.generation && slot.collider.is_some() => {
                slot.collider = None;
                slot.generation = slot.generation.wrapping_add(1);
                self.free.push(id.index);
                true
            }
            _ => false,
        }
    }

    pub fn contains(&self, id: ColliderId) -> bool {
        self.get(id).is_some()
    }

    /// Déplace un collider (ses triangles d'origine sont re-transformés).
    pub fn set_transform(&mut self, id: ColliderId, transform: impl Into<Mat4>) {
        if let Some(c) = self.get_mut(id) {
            c.set_transform(transform.into());
        }
    }

    /// Un collider désactivé est ignoré par toutes les requêtes.
    pub fn set_enabled(&mut self, id: ColliderId, enabled: bool) {
        if let Some(c) = self.get_mut(id) {
            c.enabled = enabled;
        }
    }

    pub fn user_data(&self, id: ColliderId) -> Option<u64> {
        self.get(id).map(|c| c.user)
    }

    pub fn len(&self) -> usize {
        self.slots.iter().filter(|s| s.collider.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn colliders(&self) -> impl Iterator<Item = (ColliderId, &Collider)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            s.collider
                .as_ref()
                .filter(|c| c.enabled)
                .map(|c| (ColliderId { index: i as u32, generation: s.generation }, c))
        })
    }

    /// Copie dans `out` les triangles dont la boîte touche `aabb`.
    pub fn query_triangles(&self, aabb: &Aabb, out: &mut Vec<Triangle>) {
        let mut indices = Vec::new();
        for (_, c) in self.colliders() {
            if !c.aabb.intersects(aabb) {
                continue;
            }
            match &c.grid {
                Some(grid) => {
                    indices.clear();
                    grid.query(aabb, &mut indices);
                    indices.sort_unstable();
                    indices.dedup();
                    out.extend(
                        indices
                            .iter()
                            .map(|&i| c.tris[i as usize])
                            .filter(|t| t.aabb().intersects(aabb)),
                    );
                }
                None => out.extend(c.tris.iter().filter(|t| t.aabb().intersects(aabb)).copied()),
            }
        }
    }

    /// Premier impact le long du rayon.
    pub fn raycast(&self, ray: &Ray, max_distance: f32) -> Option<RayHit> {
        self.raycast_filtered(ray, max_distance, |_, _| true)
    }

    /// Comme [`raycast`](Self::raycast) mais en ignorant les colliders refusés par `filter(id, user)`.
    pub fn raycast_filtered(
        &self,
        ray: &Ray,
        max_distance: f32,
        filter: impl Fn(ColliderId, u64) -> bool,
    ) -> Option<RayHit> {
        let mut best: Option<RayHit> = None;
        for (id, c) in self.colliders() {
            let limit = best.map_or(max_distance, |b| b.distance);
            if c.aabb.ray_hit(ray, limit).is_none() || !filter(id, c.user) {
                continue;
            }
            for tri in &c.tris {
                let limit = best.map_or(max_distance, |b| b.distance);
                if let Some(t) = tri.ray_hit(ray) {
                    if t < limit {
                        let front_face = tri.normal.dot(ray.direction) <= 0.0;
                        let normal = if front_face { tri.normal } else { -tri.normal };
                        best = Some(RayHit {
                            distance: t,
                            point: ray.at(t),
                            normal,
                            front_face,
                            collider: id,
                            user: c.user,
                        });
                    }
                }
            }
        }
        best
    }

    /// Le point est-il à l'intérieur d'un objet fermé (ou sous le terrain) ?
    /// Test : un rayon vers le haut qui touche d'abord l'**arrière** d'une face.
    pub fn is_inside_solid(&self, p: Vec3) -> bool {
        self.raycast(&Ray::new(p, Vec3::Y), 1000.0).is_some_and(|h| !h.front_face)
    }

    /// Dessine en fil de fer les triangles proches de `around`.
    pub fn debug_draw(&self, frame: &mut Frame, around: Vec3, radius: f32, color: Color) {
        let mut tris = Vec::new();
        self.query_triangles(&Aabb::from_center_half_extents(around, Vec3::splat(radius)), &mut tris);
        for t in &tris {
            // Léger décalage le long de la normale pour éviter le z-fighting.
            let o = t.normal * 0.01;
            frame.line(t.a + o, t.b + o, color);
            frame.line(t.b + o, t.c + o, color);
            frame.line(t.c + o, t.a + o, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;

    #[test]
    fn raycast_touche_la_bonne_cible() {
        let mut w = CollisionWorld::new();
        let id = w.add_box(vec3(0.0, 1.0, -10.0), Vec3::ONE, 7);
        let hit = w.raycast(&Ray::new(vec3(0.0, 1.0, 0.0), Vec3::NEG_Z), 100.0).unwrap();
        assert_eq!(hit.user, 7);
        assert_eq!(hit.collider, id);
        assert!((hit.distance - 9.5).abs() < 1e-3);
        assert!(hit.normal.abs_diff_eq(Vec3::Z, 1e-4));
        w.remove(id);
        assert!(w.raycast(&Ray::new(vec3(0.0, 1.0, 0.0), Vec3::NEG_Z), 100.0).is_none());
    }
}
