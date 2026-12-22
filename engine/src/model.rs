//! Modèles `.glb` (glTF 2.0), le format d'échange avec Blender.
//!
//! La lecture ramène tout au style du moteur : une couleur par face et un ombrage facetté.
//! - la couleur vient du matériau (« Base Color »), multipliée par les couleurs de sommets
//!   et par la texture, lue au centre de chaque face ;
//! - les faces dont le matériau émet de la lumière (« Emission ») vont dans [`Model::glow`],
//!   que le jeu dessine lumineux ;
//! - un personnage avec squelette est figé dans sa pose ; les animations sont ignorées.

use std::collections::HashMap;

use glam::{Mat4, Vec2, Vec3};
use gltf::image::{Data as Image, Format};
use gltf::mesh::Mode;

use crate::color::Color;
use crate::mesh::{MeshData, Surface, Texture, Vertex};

#[derive(Clone, Debug, Default)]
pub struct Model {
    /// Partie éclairée normalement.
    pub body: MeshData,
    /// Partie qui émet de la lumière.
    pub glow: MeshData,
}

impl Model {
    /// Lit un fichier `.glb` (ou un `.gltf` dont les données sont intégrées).
    pub fn from_glb(bytes: &[u8]) -> Result<Model, String> {
        // La bibliothèque `gltf` panique sur certains fichiers abîmés : on en fait une erreur.
        std::panic::catch_unwind(|| Self::read(bytes)).unwrap_or_else(|_| Err("fichier glTF abîmé".into()))
    }

    fn read(bytes: &[u8]) -> Result<Model, String> {
        let (doc, buffers, images) = gltf::import_slice(bytes).map_err(|e| format!("fichier glTF illisible ({e})"))?;
        let scene = doc.default_scene().or_else(|| doc.scenes().next()).ok_or("le fichier ne contient aucune scène")?;

        // Transformations globales de tous les nœuds (`None` : hors de la scène).
        let mut globals: Vec<Option<Mat4>> = vec![None; doc.nodes().len()];
        let mut stack: Vec<(gltf::Node, Mat4)> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
        while let Some((node, parent)) = stack.pop() {
            if globals[node.index()].is_some() {
                continue; // fichier invalide (cycle) : on ne boucle pas
            }
            let global = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            globals[node.index()] = Some(global);
            stack.extend(node.children().map(|c| (c, global)));
        }

        let mut model = Model::default();
        for node in doc.nodes() {
            let (Some(global), Some(mesh)) = (globals[node.index()], node.mesh()) else { continue };
            // Squelette : matrice de chaque os.
            let joints: Option<Vec<Mat4>> = node.skin().map(|skin| {
                let inverse: Vec<Mat4> = skin
                    .reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()))
                    .read_inverse_bind_matrices()
                    .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                    .unwrap_or_default();
                skin.joints()
                    .enumerate()
                    .map(|(i, j)| {
                        globals[j.index()].unwrap_or(Mat4::IDENTITY) * inverse.get(i).copied().unwrap_or(Mat4::IDENTITY)
                    })
                    .collect()
            });
            for prim in mesh.primitives() {
                model.add_primitive(&prim, global, joints.as_deref(), &buffers, &images);
            }
        }
        if model.is_empty() {
            return Err("le fichier ne contient aucune face".into());
        }
        Ok(model)
    }

    pub fn is_empty(&self) -> bool {
        self.body.is_empty() && self.glow.is_empty()
    }

    pub fn triangle_count(&self) -> usize {
        self.body.triangle_count() + self.glow.triangle_count()
    }

    fn add_primitive(
        &mut self,
        prim: &gltf::Primitive,
        global: Mat4,
        joints: Option<&[Mat4]>,
        buffers: &[gltf::buffer::Data],
        images: &[Image],
    ) {
        if prim.mode() != Mode::Triangles {
            return; // points et arêtes isolées : rien à afficher
        }
        let reader = prim.reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()));
        let Some(positions) = reader.read_positions() else { return };
        let mut positions: Vec<Vec3> = positions.map(Vec3::from).collect();

        let skin = joints.and_then(|m| Some((m, reader.read_joints(0)?.into_u16(), reader.read_weights(0)?.into_f32())));
        if let Some((matrices, ids, weights)) = skin {
            // La position du nœud lui-même ne compte pas : ce sont les os qui placent le mesh.
            for ((p, ids), weights) in positions.iter_mut().zip(ids).zip(weights) {
                let total: f32 = weights.iter().sum();
                if total > 1e-6 {
                    let blended = ids.iter().zip(weights).fold(Vec3::ZERO, |acc, (&i, w)| {
                        let m = matrices.get(i as usize).copied().unwrap_or(Mat4::IDENTITY);
                        acc + m.transform_point3(*p) * w
                    });
                    *p = blended / total;
                }
            }
        } else {
            for p in &mut positions {
                *p = global.transform_point3(*p);
            }
        }
        // Un objet « miroir » (échelle négative) inverse le sens des faces.
        let mirrored = joints.is_none() && global.determinant() < 0.0;

        let indices: Vec<u32> = match reader.read_indices() {
            Some(i) => i.into_u32().collect(),
            None => (0..positions.len() as u32).collect(),
        };
        let colors: Option<Vec<Vec3>> =
            reader.read_colors(0).map(|c| c.into_rgb_f32().map(Vec3::from).collect());

        let material = prim.material();
        let pbr = material.pbr_metallic_roughness();
        let [r, g, b, _] = pbr.base_color_factor();
        let base = Vec3::new(r, g, b);
        let surface = surface_of(&material);
        let emission = Vec3::from(material.emissive_factor()) * material.emissive_strength().unwrap_or(1.0);
        let texture = |info: Option<gltf::texture::Info>| {
            info.and_then(|t| {
                let transform = t.texture_transform();
                let set = transform.as_ref().and_then(|x| x.tex_coord()).unwrap_or(t.tex_coord());
                let uvs: Vec<Vec2> = reader.read_tex_coords(set)?.into_f32().map(Vec2::from).collect();
                let image = images.get(t.texture().source().index())?;
                let (offset, rotation, scale) =
                    transform.map_or((Vec2::ZERO, 0.0, Vec2::ONE), |x| (x.offset().into(), x.rotation(), x.scale().into()));
                Some((image, uvs, offset, rotation, scale))
            })
        };
        let base_texture = texture(pbr.base_color_texture());
        let glow_texture = texture(material.emissive_texture());
        // Couleur de la texture au centre de la face
        let sample = |tex: &Option<(&Image, Vec<Vec2>, Vec2, f32, Vec2)>, tri: [usize; 3]| -> Vec3 {
            let Some((image, uvs, offset, rotation, scale)) = tex else { return Vec3::ONE };
            let [Some(a), Some(b), Some(c)] = tri.map(|i| uvs.get(i).copied()) else { return Vec3::ONE };
            let uv = (a + b + c) / 3.0 * *scale;
            let (s, co) = rotation.sin_cos();
            sample_image(image, Vec2::new(co * uv.x + s * uv.y, co * uv.y - s * uv.x) + *offset)
        };

        for t in indices.chunks_exact(3) {
            let mut tri = [t[0] as usize, t[1] as usize, t[2] as usize];
            if mirrored {
                tri.swap(1, 2);
            }
            let [Some(a), Some(b), Some(c)] = tri.map(|i| positions.get(i).copied()) else { continue };
            let normal = (b - a).cross(c - a).normalize_or_zero();
            if normal == Vec3::ZERO || !(a + b + c).is_finite() {
                continue; // face sans surface
            }
            let light = if emission.max_element() > 0.0 { emission * sample(&glow_texture, tri) } else { Vec3::ZERO };
            let (part, face) = if light.max_element() > 0.01 {
                // Une émission forte garde sa teinte au lieu de virer au blanc.
                (&mut self.glow, light / light.max_element().max(1.0))
            } else {
                (&mut self.body, base * sample(&base_texture, tri))
            };
            let glowing = light.max_element() > 0.01;
            let first = part.vertices.len() as u32;
            for (i, p) in tri.into_iter().zip([a, b, c]) {
                let tint = colors.as_ref().filter(|_| !glowing).and_then(|c| c.get(i)).copied().unwrap_or(Vec3::ONE);
                part.vertices.push(Vertex {
                    position: p.to_array(),
                    normal: normal.to_array(),
                    color: (face * tint).to_array(),
                    surface: surface.pack(),
                });
            }
            part.indices.extend([first, first + 1, first + 2]);
        }
    }

    /// Écrit le modèle en `.glb`, avec un matériau par couleur (facile à retoucher dans Blender).
    pub fn to_glb(&self, name: &str) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let (mut views, mut accessors, mut materials, mut primitives) = (vec![], vec![], vec![], vec![]);

        for (mesh, glow) in [(&self.body, false), (&self.glow, true)] {
            // Faces regroupées par couleur, dans l'ordre d'apparition
            let mut groups: Vec<([f32; 3], Surface, Vec<[u32; 3]>)> = Vec::new();
            let mut index: HashMap<([u32; 3], [u8; 4]), usize> = HashMap::new();
            for t in mesh.indices.chunks_exact(3) {
                let Vertex { color, surface, .. } = mesh.vertices[t[0] as usize];
                let k = *index.entry((color.map(f32::to_bits), surface)).or_insert_with(|| {
                    groups.push((color, Surface::unpack(surface), Vec::new()));
                    groups.len() - 1
                });
                groups[k].2.push([t[0], t[1], t[2]]);
            }
            for (color, surface, tris) in groups {
                // Sommets fusionnés : dans Blender, les faces restent reliées entre elles.
                let mut points: Vec<[f32; 3]> = Vec::new();
                let mut shared: HashMap<[u32; 3], u32> = HashMap::new();
                let mut indices: Vec<u32> = Vec::new();
                for i in tris.into_iter().flatten() {
                    let p = mesh.vertices[i as usize].position.map(|v| v + 0.0); // -0.0 → 0.0
                    indices.push(*shared.entry(p.map(f32::to_bits)).or_insert_with(|| {
                        points.push(p);
                        points.len() as u32 - 1
                    }));
                }
                let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
                for p in &points {
                    min = min.min((*p).into());
                    max = max.max((*p).into());
                }
                let a = accessors.len();
                let (n_points, n_indices) = (points.len(), indices.len());
                for (data, target) in
                    [(bytemuck::cast_slice::<_, u8>(&points), 34962), (bytemuck::cast_slice::<_, u8>(&indices), 34963)]
                {
                    views.push(format!(
                        r#"{{"buffer":0,"byteOffset":{},"byteLength":{},"target":{target}}}"#,
                        bin.len(),
                        data.len()
                    ));
                    bin.extend_from_slice(data);
                }
                accessors.push(format!(
                    r#"{{"bufferView":{a},"componentType":5126,"count":{n_points},"type":"VEC3","min":{:?},"max":{:?}}}"#,
                    min.to_array(),
                    max.to_array()
                ));
                accessors.push(format!(
                    r#"{{"bufferView":{},"componentType":5125,"count":{n_indices},"type":"SCALAR"}}"#,
                    a + 1
                ));
                primitives.push(format!(
                    r#"{{"attributes":{{"POSITION":{a}}},"indices":{},"material":{}}}"#,
                    a + 1,
                    materials.len()
                ));
                let [r, g, b] = color.map(|v| v.clamp(0.0, 1.0));
                let emissive = if glow { format!(r#","emissiveFactor":[{r},{g},{b}]"#) } else { String::new() };
                materials.push(format!(
                    r#"{{"name":"{} {}","pbrMetallicRoughness":{{"baseColorFactor":[{r},{g},{b},1],"metallicFactor":{},"roughnessFactor":{}}}{emissive}}}"#,
                    if glow { "lumiere" } else { surface.texture.label() },
                    materials.len() + 1,
                    surface.metallic,
                    surface.roughness,
                ));
            }
        }

        let name: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\')).collect();
        let mut json = format!(
            r#"{{"asset":{{"version":"2.0","generator":"fastfps"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"{name}","mesh":0}}],"meshes":[{{"name":"{name}","primitives":[{}]}}],"materials":[{}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
            primitives.join(","),
            materials.join(","),
            accessors.join(","),
            views.join(","),
            bin.len()
        )
        .into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');

        let mut out = Vec::with_capacity(28 + json.len() + bin.len());
        let word = |out: &mut Vec<u8>, v: usize| out.extend_from_slice(&(v as u32).to_le_bytes());
        out.extend_from_slice(b"glTF");
        word(&mut out, 2);
        word(&mut out, 28 + json.len() + bin.len());
        word(&mut out, json.len());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json);
        word(&mut out, bin.len());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }
}

/// Matière d'un matériau : rugosité et métal de Blender. Le nom du matériau peut choisir la
/// texture (« metal », « maconnerie 3 »…) ; sinon elle se déduit du métal.
fn surface_of(material: &gltf::Material) -> Surface {
    let pbr = material.pbr_metallic_roughness();
    let name = material.name().unwrap_or_default().to_lowercase();
    let named = Texture::ALL.into_iter().find(|t| name.starts_with(t.label()));
    let texture = named.unwrap_or(if pbr.metallic_factor() > 0.5 { Texture::Metal } else { Texture::Rock });
    Surface::new(pbr.roughness_factor(), pbr.metallic_factor(), texture)
}

/// Pixel (couleur linéaire) le plus proche de `uv`, l'image se répétant à l'infini.
fn sample_image(image: &Image, uv: Vec2) -> Vec3 {
    let (channels, bytes) = match image.format {
        Format::R8 => (1, 1),
        Format::R8G8 => (2, 1),
        Format::R8G8B8 => (3, 1),
        Format::R8G8B8A8 => (4, 1),
        Format::R16 => (1, 2),
        Format::R16G16 => (2, 2),
        Format::R16G16B16 => (3, 2),
        Format::R16G16B16A16 => (4, 2),
        _ => return Vec3::ONE,
    };
    if !uv.is_finite() || image.width == 0 || image.height == 0 {
        return Vec3::ONE;
    }
    let pick = |v: f32, n: u32| (((v - v.floor()) * n as f32) as u32).min(n - 1) as usize;
    let at = (pick(uv.y, image.height) * image.width as usize + pick(uv.x, image.width)) * channels * bytes;
    let read = |c: usize| -> f32 {
        let i = at + c * bytes;
        match (bytes, image.pixels.get(i), image.pixels.get(i + 1)) {
            (1, Some(&v), _) => v as f32 / 255.0,
            (2, Some(&a), Some(&b)) => u16::from_ne_bytes([a, b]) as f32 / 65535.0,
            _ => 1.0,
        }
    };
    // Une image en niveaux de gris n'a qu'un canal de couleur.
    let rgb = if channels < 3 { [read(0); 3] } else { [read(0), read(1), read(2)] };
    Vec3::from(Color::srgb(rgb[0], rgb[1], rgb[2]).rgb())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn sample_model() -> Model {
        Model {
            body: MeshData::cuboid(Vec3::new(1.0, 2.0, 3.0), Color::hex(0x4a1c1e)),
            glow: MeshData::icosphere(0.5, 1, Color::hex(0xffd040)),
        }
    }

    #[test]
    fn aller_retour_glb() {
        let m = sample_model();
        let r = Model::from_glb(&m.to_glb("essai")).unwrap();
        for (a, b) in [(&m.body, &r.body), (&m.glow, &r.glow)] {
            assert_eq!(a.triangle_count(), b.triangle_count());
            for (va, vb) in a.vertices.iter().zip(&b.vertices) {
                assert!(Vec3::from(va.position).distance(vb.position.into()) < 1e-5);
                assert!(Vec3::from(va.normal).distance(vb.normal.into()) < 1e-3);
                assert!(Vec3::from(va.color).distance(vb.color.into()) < 1e-5);
            }
        }
    }

    #[test]
    fn un_fichier_abime_ne_plante_pas() {
        let good = sample_model().to_glb("essai");
        assert!(Model::from_glb(&[]).is_err());
        assert!(Model::from_glb(b"pas un modele").is_err());
        for n in (0..good.len()).step_by(97) {
            assert!(Model::from_glb(&good[..n]).is_err());
        }
        // Octets modifiés n'importe où : erreur ou modèle bizarre, mais jamais de panique.
        for i in (0..good.len()).step_by(7) {
            let mut bad = good.clone();
            bad[i] ^= 0x5a;
            let _ = Model::from_glb(&bad);
        }
    }

    #[test]
    fn la_texture_se_repete() {
        let image = Image { pixels: vec![255, 0, 0, 0, 0, 255], format: Format::R8G8B8, width: 2, height: 1 };
        assert_eq!(sample_image(&image, Vec2::new(0.25, 0.5)), Vec3::X);
        assert_eq!(sample_image(&image, Vec2::new(-0.25, 7.5)), Vec3::Z);
    }
}
