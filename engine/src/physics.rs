//! Collisions pour FPS low-poly.
//!
//! - Le monde ([`CollisionWorld`]) est une liste de *colliders*, chacun étant un ensemble
//!   de triangles (le plus souvent le mesh visuel lui-même : en low-poly, il est assez simple).
//! - Deux niveaux d'arbres (BVH) accélèrent les requêtes : les objets du monde, puis leurs triangles.
//! - Les colliders peuvent être déplacés (`set_transform`) : cibles mobiles, portes…
//! - Le contrôleur de personnage (déplacements FPS) est dans [`crate::character`],
//!   réexporté ici pour la compatibilité.

use std::sync::OnceLock;

use glam::{Mat4, Vec3};

use crate::bvh::Bvh;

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
        // Une composante nulle donnerait 0 × ∞ quand l'origine est pile sur une face.
        let d = ray.direction;
        let inv = Vec3::select(d.abs().cmplt(Vec3::splat(1e-20)), Vec3::splat(1e-20), d).recip();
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
// Monde de collision
// =============================================================================

struct Collider {
    local: Vec<Triangle>,
    tris: Vec<Triangle>,
    aabb: Aabb,
    bvh: Bvh,
    enabled: bool,
    /// Déjà déplacé depuis sa création : rangé à part pour ne pas refaire l'arbre du monde.
    moving: bool,
    user: u64,
}

impl Collider {
    fn set_transform(&mut self, m: Mat4) {
        self.tris.clear();
        self.tris.extend(self.local.iter().filter_map(|t| {
            Triangle::new(m.transform_point3(t.a), m.transform_point3(t.b), m.transform_point3(t.c))
        }));
        let boxes: Vec<Aabb> = self.tris.iter().map(Triangle::aabb).collect();
        if self.bvh.len() == boxes.len() && !boxes.is_empty() {
            self.bvh.refit(&boxes);
        } else {
            self.bvh = Bvh::build(&boxes);
        }
        self.aabb = boxes.iter().fold(Aabb::EMPTY, |a, b| a.union(b));
    }
}

/// Index des objets du monde. Reconstruit à la première requête qui suit un changement.
struct Broad {
    bvh: Bvh,
    /// Emplacement (`slots`) de chaque élément de l'arbre.
    fixed: Vec<u32>,
    moving: Vec<u32>,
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
    broad: OnceLock<Broad>,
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
            bvh: Bvh::default(),
            enabled: true,
            moving: false,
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
        self.broad = OnceLock::new();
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
                self.broad = OnceLock::new();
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
            if !std::mem::replace(&mut c.moving, true) {
                self.broad = OnceLock::new();
            }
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

    fn broad(&self) -> &Broad {
        self.broad.get_or_init(|| {
            let (mut fixed, mut moving, mut boxes) = (Vec::new(), Vec::new(), Vec::new());
            for (i, slot) in self.slots.iter().enumerate() {
                match &slot.collider {
                    Some(c) if c.moving => moving.push(i as u32),
                    Some(c) => {
                        fixed.push(i as u32);
                        boxes.push(c.aabb);
                    }
                    None => {}
                }
            }
            Broad { bvh: Bvh::build(&boxes), fixed, moving }
        })
    }

    fn slot(&self, i: u32) -> Option<(ColliderId, &Collider)> {
        let slot = &self.slots[i as usize];
        let c = slot.collider.as_ref().filter(|c| c.enabled)?;
        Some((ColliderId { index: i, generation: slot.generation }, c))
    }

    /// Appelle `f` pour chaque triangle dont la boîte touche `aabb`, jusqu'à ce qu'elle renvoie `false`.
    /// Renvoie `false` si le parcours a été arrêté.
    pub fn each_triangle(&self, aabb: &Aabb, mut f: impl FnMut(&Triangle) -> bool) -> bool {
        let mut visit = |i: u32| match self.slot(i) {
            Some((_, c)) if c.aabb.intersects(aabb) => c.bvh.query(aabb, |k| {
                let t = &c.tris[k as usize];
                !t.aabb().intersects(aabb) || f(t)
            }),
            _ => true,
        };
        let broad = self.broad();
        broad.bvh.query(aabb, |k| visit(broad.fixed[k as usize])) && broad.moving.iter().all(|&i| visit(i))
    }

    /// Copie dans `out` les triangles dont la boîte touche `aabb`.
    pub fn query_triangles(&self, aabb: &Aabb, out: &mut Vec<Triangle>) {
        self.each_triangle(aabb, |t| {
            out.push(*t);
            true
        });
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
        let mut visit = |i: u32, limit: f32| {
            let Some((id, c)) = self.slot(i) else { return limit };
            if c.aabb.ray_hit(ray, limit).is_none() || !filter(id, c.user) {
                return limit;
            }
            c.bvh.raycast(ray, limit, |k, limit| {
                let tri = &c.tris[k as usize];
                let Some(t) = tri.ray_hit(ray).filter(|t| *t < limit) else { return limit };
                let front_face = tri.normal.dot(ray.direction) <= 0.0;
                let normal = if front_face { tri.normal } else { -tri.normal };
                best = Some(RayHit { distance: t, point: ray.at(t), normal, front_face, collider: id, user: c.user });
                t
            })
        };
        let broad = self.broad();
        let mut limit = broad.bvh.raycast(ray, max_distance, |k, limit| visit(broad.fixed[k as usize], limit));
        for &i in &broad.moving {
            limit = visit(i, limit);
        }
        best
    }

    /// Le point est-il à l'intérieur d'un objet fermé (ou sous le terrain) ?
    /// Test : un rayon vers le haut sort de plus d'objets qu'il n'en traverse en entier. On compte
    /// toutes les faces : deux objets posés l'un sur l'autre ont des faces confondues, et la
    /// première touchée serait tirée au sort.
    pub fn is_inside_solid(&self, p: Vec3) -> bool {
        // Très légèrement penché, pour ne pas tomber pile sur l'arête de deux triangles.
        let ray = Ray::new(p, Vec3::new(0.0013, 1.0, 0.0021));
        let end = ray.at(1000.0);
        let mut depth = 0;
        self.each_triangle(&Aabb::new(p.min(end), p.max(end)), |t| {
            if t.ray_hit(&ray).is_some_and(|d| d > 0.0) {
                depth += if t.normal.dot(ray.direction) > 0.0 { 1 } else { -1 };
            }
            true
        });
        depth > 0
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

    /// Les arbres doivent donner exactement les mêmes réponses qu'un parcours complet.
    #[test]
    fn les_arbres_ne_changent_pas_les_reponses() {
        let mut rng = crate::noise::Rng::new(9);
        let mut w = CollisionWorld::new();
        let mut ids = Vec::new();
        for i in 0..150 {
            let mesh = if i % 3 == 0 {
                MeshData::icosphere(rng.range(0.5, 4.0), 2, Color::WHITE)
            } else {
                MeshData::cuboid(vec3(rng.range(0.5, 6.0), rng.range(0.5, 6.0), rng.range(0.5, 6.0)), Color::WHITE)
            };
            let at = vec3(rng.range(-30.0, 30.0), rng.range(-8.0, 8.0), rng.range(-30.0, 30.0));
            ids.push(w.add_mesh(&mesh, Mat4::from_translation(at), i));
        }
        for (i, id) in ids.iter().enumerate() {
            match i % 10 {
                0 => w.set_transform(*id, Mat4::from_rotation_y(1.0) * Mat4::from_translation(vec3(i as f32 * 0.1, 0.0, 3.0))),
                1 => w.set_enabled(*id, false),
                2 => {
                    w.remove(*id);
                }
                _ => {}
            }
        }
        let all: Vec<Triangle> = (0..w.slots.len() as u32).filter_map(|i| w.slot(i)).flat_map(|(_, c)| c.tris.clone()).collect();
        for i in 0..400 {
            let from = vec3(rng.range(-35.0, 35.0), rng.range(-10.0, 10.0), rng.range(-35.0, 35.0));
            // Un rayon sur quatre suit un axe (cas limite : composantes nulles).
            let dir = if i % 4 == 0 { Vec3::NEG_Y } else { rng.unit_vector() };
            let ray = Ray::new(from, dir);
            let slow = all.iter().filter_map(|t| t.ray_hit(&ray)).filter(|t| *t < 60.0).fold(f32::INFINITY, f32::min);
            let fast = w.raycast(&ray, 60.0).map_or(f32::INFINITY, |h| h.distance);
            assert!(slow == fast || (slow - fast).abs() < 1e-4, "{slow} / {fast}");

            let aabb = Aabb::from_center_half_extents(from, Vec3::splat(rng.range(0.2, 6.0)));
            let mut found = Vec::new();
            w.query_triangles(&aabb, &mut found);
            assert_eq!(found.len(), all.iter().filter(|t| t.aabb().intersects(&aabb)).count());
        }
    }

    #[test]
    fn dedans_ou_dehors_meme_avec_des_faces_confondues() {
        let mut w = CollisionWorld::new();
        w.add_box(vec3(0.0, 1.0, 0.0), vec3(4.0, 1.0, 4.0), 0); // 0 → 2
        w.add_box(vec3(0.0, 2.1, 0.0), vec3(3.0, 0.1, 3.0), 0); // 2 → 2.2, posé dessus
        w.add_box(vec3(0.0, 8.0, 0.0), vec3(4.0, 1.0, 4.0), 0); // plafond, plus haut
        for x in [0.0, 0.7, -1.3] {
            assert!(w.is_inside_solid(vec3(x, 1.0, 0.0)));
            assert!(w.is_inside_solid(vec3(x, 2.1, 0.0)));
            assert!(w.is_inside_solid(vec3(x, 8.0, 0.0)));
            assert!(!w.is_inside_solid(vec3(x, 3.0, 0.0)));
            assert!(!w.is_inside_solid(vec3(x, -1.0, 0.0)));
            assert!(!w.is_inside_solid(vec3(x, 12.0, 0.0)));
        }
    }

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
