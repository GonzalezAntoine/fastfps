//! Données de mesh côté CPU et générateurs de formes low-poly.
//!
//! Toutes les formes sont générées en **flat shading** : chaque triangle possède ses
//! propres sommets avec la normale de la face, ce qui donne le rendu facetté typique
//! du low-poly. Les couleurs sont stockées par sommet (donc par face).
//!
//! Conventions : triangles en sens anti-horaire (CCW) vus de l'extérieur, Y vers le haut.
//! `cuboid`, `ramp`, `icosphere`, `plane` sont centrés sur l'origine ;
//! `cylinder` et `cone` ont leur **base** à l'origine (pratique pour poser au sol).

use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec2, Vec3};

use crate::color::Color;
use crate::noise;
use crate::physics::Aabb;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// Matière, voir [`Surface::pack`].
    pub surface: [u8; 4],
}

/// Relief et usure dessinés sur une face (textures générées par le moteur).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Texture {
    #[default]
    Rock = 0,
    /// Pierres taillées et joints.
    Masonry = 1,
    Metal = 2,
    /// Fibres : bois, cuir, chair, os.
    Organic = 3,
    /// Aucune.
    Smooth = 4,
    /// Lave animée (ignore l'éclairage).
    Lava = 5,
}

impl Texture {
    pub const ALL: [Texture; 6] =
        [Texture::Rock, Texture::Masonry, Texture::Metal, Texture::Organic, Texture::Smooth, Texture::Lava];

    /// Nom utilisé pour les matériaux des fichiers `.glb`.
    pub fn label(self) -> &'static str {
        match self {
            Texture::Rock => "roche",
            Texture::Masonry => "maconnerie",
            Texture::Metal => "metal",
            Texture::Organic => "organique",
            Texture::Smooth => "lisse",
            Texture::Lava => "lave",
        }
    }
}

/// Matière d'une face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// 0 = miroir, 1 = mat.
    pub roughness: f32,
    /// 0 = pierre, bois… 1 = métal.
    pub metallic: f32,
    pub texture: Texture,
}

impl Default for Surface {
    fn default() -> Self {
        Self::new(0.85, 0.0, Texture::Rock)
    }
}

impl Surface {
    pub const fn new(roughness: f32, metallic: f32, texture: Texture) -> Self {
        Self { roughness, metallic, texture }
    }

    pub fn pack(self) -> [u8; 4] {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [byte(self.roughness), byte(self.metallic), self.texture as u8, 0]
    }

    pub fn unpack(b: [u8; 4]) -> Self {
        let texture = Texture::ALL.get(b[2] as usize).copied().unwrap_or_default();
        Self { roughness: b[0] as f32 / 255.0, metallic: b[1] as f32 / 255.0, texture }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Matrice pour transformer les normales (inverse transposée), robuste aux échelles nulles.
pub(crate) fn normal_matrix(m: Mat4) -> Mat3 {
    let m3 = Mat3::from_mat4(m);
    if m3.determinant().abs() < 1e-12 {
        Mat3::IDENTITY
    } else {
        m3.inverse().transpose()
    }
}

/// Construit un mesh triangle par triangle.
#[derive(Default)]
pub struct MeshBuilder {
    mesh: MeshData,
}

impl MeshBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute un triangle (a, b, c en sens anti-horaire vu de face).
    pub fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, color: Color) -> &mut Self {
        let n = (b - a).cross(c - a).normalize_or_zero();
        let base = self.mesh.vertices.len() as u32;
        let col = color.rgb();
        for p in [a, b, c] {
            self.mesh.vertices.push(Vertex {
                position: p.to_array(),
                normal: n.to_array(),
                color: col,
                surface: Surface::default().pack(),
            });
        }
        self.mesh.indices.extend([base, base + 1, base + 2]);
        self
    }

    /// Ajoute un quadrilatère (a, b, c, d en sens anti-horaire vu de face).
    pub fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: Color) -> &mut Self {
        self.triangle(a, b, c, color);
        self.triangle(a, c, d, color)
    }

    /// Ajoute un triangle en l'orientant automatiquement pour qu'il « regarde »
    /// à l'opposé du point `inside` (idéal pour les formes convexes).
    pub fn triangle_outward(
        &mut self,
        a: Vec3,
        b: Vec3,
        c: Vec3,
        inside: Vec3,
        color: Color,
    ) -> &mut Self {
        let n = (b - a).cross(c - a);
        let centroid = (a + b + c) / 3.0;
        if n.dot(centroid - inside) < 0.0 {
            self.triangle(a, c, b, color)
        } else {
            self.triangle(a, b, c, color)
        }
    }

    /// Ajoute un autre mesh transformé (pour composer des modèles : arbre, arme…).
    pub fn append(&mut self, mesh: &MeshData, transform: impl Into<Mat4>) -> &mut Self {
        self.mesh.append(mesh, transform);
        self
    }

    pub fn build(self) -> MeshData {
        self.mesh
    }
}

impl MeshData {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn aabb(&self) -> Aabb {
        Aabb::from_points(self.vertices.iter().map(|v| Vec3::from(v.position)))
    }

    /// Sphère englobante (centre, rayon), utilisée pour le frustum culling.
    pub fn bounding_sphere(&self) -> (Vec3, f32) {
        if self.vertices.is_empty() {
            return (Vec3::ZERO, 0.0);
        }
        let center = self.aabb().center();
        let radius = self
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position).distance(center))
            .fold(0.0, f32::max);
        (center, radius)
    }

    /// Fusionne `other` (transformé) dans ce mesh.
    pub fn append(&mut self, other: &MeshData, transform: impl Into<Mat4>) {
        let m: Mat4 = transform.into();
        let nm = normal_matrix(m);
        let base = self.vertices.len() as u32;
        self.vertices.extend(other.vertices.iter().map(|v| Vertex {
            position: m.transform_point3(Vec3::from(v.position)).to_array(),
            normal: (nm * Vec3::from(v.normal)).normalize_or_zero().to_array(),
            color: v.color,
            surface: v.surface,
        }));
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }

    pub fn transformed(&self, transform: impl Into<Mat4>) -> MeshData {
        let mut m = MeshData::default();
        m.append(self, transform);
        m
    }

    /// Recalcule les normales de face. Suppose que les sommets ne sont pas partagés
    /// entre triangles (c'est le cas de tout ce que produit ce module).
    pub fn recompute_flat_normals(&mut self) {
        for tri in self.indices.chunks_exact(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from(self.vertices[i as usize].position));
            let n = (b - a).cross(c - a).normalize_or_zero().to_array();
            for &i in tri {
                self.vertices[i as usize].normal = n;
            }
        }
    }

    /// Déplace aléatoirement les sommets (de manière cohérente entre faces voisines).
    /// Transforme une icosphère en joli rocher low-poly.
    pub fn jittered(&self, amount: f32, seed: u32) -> MeshData {
        let mut m = self.clone();
        for v in &mut m.vertices {
            let p = Vec3::from(v.position);
            let q = (p * 1000.0).round();
            let offset = noise::hash3(q.x as i32, q.y as i32, q.z as i32, seed) * amount;
            v.position = (p + offset).to_array();
        }
        m.recompute_flat_normals();
        m
    }

    /// Copie avec toutes les faces de la même couleur.
    pub fn recolored(&self, color: Color) -> MeshData {
        let mut m = self.clone();
        for v in &mut m.vertices {
            v.color = color.rgb();
        }
        m
    }

    /// Copie avec la même matière partout.
    pub fn with_surface(&self, surface: Surface) -> MeshData {
        let mut m = self.clone();
        for v in &mut m.vertices {
            v.surface = surface.pack();
        }
        m
    }

    // ---- Formes ----------------------------------------------------------------

    /// Pavé centré sur l'origine.
    pub fn cuboid(size: Vec3, color: Color) -> MeshData {
        let h = size * 0.5;
        let mut b = MeshBuilder::new();
        // (normale, vecteur « haut » de la face) ; u = v × n donne u × v = n.
        let faces = [
            (Vec3::X, Vec3::Y),
            (Vec3::NEG_X, Vec3::Y),
            (Vec3::Z, Vec3::Y),
            (Vec3::NEG_Z, Vec3::Y),
            (Vec3::Y, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::Z),
        ];
        for (n, v) in faces {
            let u = v.cross(n);
            let (c, uu, vv) = (n * h, u * h, v * h);
            b.quad(c - uu - vv, c + uu - vv, c + uu + vv, c - uu + vv, color);
        }
        b.build()
    }

    /// Plan horizontal (normale +Y) centré sur l'origine.
    pub fn plane(size: Vec2, color: Color) -> MeshData {
        let (x, z) = (size.x * 0.5, size.y * 0.5);
        let mut b = MeshBuilder::new();
        b.quad(
            Vec3::new(-x, 0.0, z),
            Vec3::new(x, 0.0, z),
            Vec3::new(x, 0.0, -z),
            Vec3::new(-x, 0.0, -z),
            color,
        );
        b.build()
    }

    /// Rampe (prisme) inscrite dans la boîte `size` centrée sur l'origine.
    /// Le bas de la pente est côté +Z, le haut côté -Z.
    pub fn ramp(size: Vec3, color: Color) -> MeshData {
        let h = size * 0.5;
        let b0 = Vec3::new(-h.x, -h.y, h.z);
        let b1 = Vec3::new(h.x, -h.y, h.z);
        let b2 = Vec3::new(h.x, -h.y, -h.z);
        let b3 = Vec3::new(-h.x, -h.y, -h.z);
        let t2 = Vec3::new(h.x, h.y, -h.z);
        let t3 = Vec3::new(-h.x, h.y, -h.z);
        let mut b = MeshBuilder::new();
        b.quad(b0, b3, b2, b1, color); // dessous
        b.quad(b2, b3, t3, t2, color); // dos
        b.quad(b0, b1, t2, t3, color); // pente
        b.triangle(b1, b2, t2, color); // côté +X
        b.triangle(b3, b0, t3, color); // côté -X
        b.build()
    }

    /// Icosphère centrée. `subdivisions` : 0 = 20 faces, 1 = 80, 2 = 320…
    pub fn icosphere(radius: f32, subdivisions: u32, color: Color) -> MeshData {
        let t = (1.0 + 5f32.sqrt()) / 2.0;
        let base = [
            Vec3::new(-1.0, t, 0.0),
            Vec3::new(1.0, t, 0.0),
            Vec3::new(-1.0, -t, 0.0),
            Vec3::new(1.0, -t, 0.0),
            Vec3::new(0.0, -1.0, t),
            Vec3::new(0.0, 1.0, t),
            Vec3::new(0.0, -1.0, -t),
            Vec3::new(0.0, 1.0, -t),
            Vec3::new(t, 0.0, -1.0),
            Vec3::new(t, 0.0, 1.0),
            Vec3::new(-t, 0.0, -1.0),
            Vec3::new(-t, 0.0, 1.0),
        ]
        .map(|v| v.normalize());
        const FACES: [[usize; 3]; 20] = [
            [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
            [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
            [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
            [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
        ];
        let mut tris: Vec<[Vec3; 3]> =
            FACES.iter().map(|f| [base[f[0]], base[f[1]], base[f[2]]]).collect();
        for _ in 0..subdivisions.min(5) {
            let mut next = Vec::with_capacity(tris.len() * 4);
            for [a, b, c] in tris {
                let ab = ((a + b) * 0.5).normalize();
                let bc = ((b + c) * 0.5).normalize();
                let ca = ((c + a) * 0.5).normalize();
                next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            tris = next;
        }
        let mut b = MeshBuilder::new();
        for [p0, p1, p2] in tris {
            b.triangle_outward(p0 * radius, p1 * radius, p2 * radius, Vec3::ZERO, color);
        }
        b.build()
    }

    /// Cylindre vertical, base à l'origine.
    pub fn cylinder(radius: f32, height: f32, segments: u32, color: Color) -> MeshData {
        let n = segments.max(3);
        let inside = Vec3::new(0.0, height * 0.5, 0.0);
        let top = Vec3::new(0.0, height, 0.0);
        let mut b = MeshBuilder::new();
        for i in 0..n {
            let a0 = i as f32 / n as f32 * TAU;
            let a1 = (i + 1) as f32 / n as f32 * TAU;
            let p0 = Vec3::new(a0.cos() * radius, 0.0, a0.sin() * radius);
            let p1 = Vec3::new(a1.cos() * radius, 0.0, a1.sin() * radius);
            let (q0, q1) = (p0 + top, p1 + top);
            b.triangle_outward(p0, p1, q1, inside, color);
            b.triangle_outward(p0, q1, q0, inside, color);
            b.triangle_outward(Vec3::ZERO, p0, p1, inside, color);
            b.triangle_outward(top, q0, q1, inside, color);
        }
        b.build()
    }

    /// Cône vertical, base à l'origine, pointe en `height`.
    pub fn cone(radius: f32, height: f32, segments: u32, color: Color) -> MeshData {
        let n = segments.max(3);
        let inside = Vec3::new(0.0, height * 0.25, 0.0);
        let apex = Vec3::new(0.0, height, 0.0);
        let mut b = MeshBuilder::new();
        for i in 0..n {
            let a0 = i as f32 / n as f32 * TAU;
            let a1 = (i + 1) as f32 / n as f32 * TAU;
            let p0 = Vec3::new(a0.cos() * radius, 0.0, a0.sin() * radius);
            let p1 = Vec3::new(a1.cos() * radius, 0.0, a1.sin() * radius);
            b.triangle_outward(p0, p1, apex, inside, color);
            b.triangle_outward(Vec3::ZERO, p0, p1, inside, color);
        }
        b.build()
    }

    /// Terrain carré centré sur l'origine, `cells` × `cells` cases.
    /// `height(x, z)` donne l'altitude, `color(centre, normale)` la couleur de chaque face.
    pub fn terrain(
        size: f32,
        cells: u32,
        height: impl Fn(f32, f32) -> f32,
        color: impl Fn(Vec3, Vec3) -> Color,
    ) -> MeshData {
        let n = cells.max(1);
        let step = size / n as f32;
        let half = size * 0.5;
        // Hauteurs pré-calculées pour ne pas évaluer la fonction 6 fois par case.
        let stride = (n + 1) as usize;
        let mut heights = Vec::with_capacity(stride * stride);
        for j in 0..=n {
            for i in 0..=n {
                let (x, z) = (-half + i as f32 * step, -half + j as f32 * step);
                heights.push(height(x, z));
            }
        }
        let p = |i: u32, j: u32| {
            let (x, z) = (-half + i as f32 * step, -half + j as f32 * step);
            Vec3::new(x, heights[j as usize * stride + i as usize], z)
        };
        let mut b = MeshBuilder::new();
        let tri = |b: &mut MeshBuilder, a: Vec3, c1: Vec3, c2: Vec3| {
            let normal = (c1 - a).cross(c2 - a).normalize_or_zero();
            b.triangle(a, c1, c2, color((a + c1 + c2) / 3.0, normal));
        };
        for j in 0..n {
            for i in 0..n {
                let a = p(i, j + 1);
                let bb = p(i + 1, j + 1);
                let c = p(i + 1, j);
                let d = p(i, j);
                // On alterne la diagonale : ça casse la régularité de la grille.
                if (i + j) % 2 == 0 {
                    tri(&mut b, a, bb, c);
                    tri(&mut b, a, c, d);
                } else {
                    tri(&mut b, a, bb, d);
                    tri(&mut b, bb, c, d);
                }
            }
        }
        b.build()
    }
}
