//! Rendu : [`Frame`] est la liste de ce que le jeu veut afficher pour une image,
//! le `Renderer` (interne) la transforme en appels GPU.

mod capture;
mod detail;
pub mod font;
mod post;
mod renderer;

pub(crate) use renderer::Renderer;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3};

use crate::camera::Camera;
use crate::color::Color;
use crate::physics::Aabb;

/// Identifiant d'un mesh envoyé au GPU (`ctx.create_mesh`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshId(pub(crate) u32);

impl MeshId {
    /// Mesh inexistant : ignoré au rendu (utile pour construire un niveau sans GPU, en test).
    pub const NONE: MeshId = MeshId(u32::MAX);
}

/// Éclairage et atmosphère de la scène.
#[derive(Clone, Copy, Debug)]
pub struct Environment {
    /// Direction **vers** le soleil.
    pub sun_direction: Vec3,
    pub sun_color: Color,
    pub sun_intensity: f32,
    /// Lumière ambiante venant du ciel (faces tournées vers le haut).
    pub ambient_sky: Color,
    /// Lumière ambiante venant du sol (faces tournées vers le bas).
    pub ambient_ground: Color,
    pub sky_zenith: Color,
    /// Couleur de l'horizon, aussi utilisée pour le brouillard.
    pub sky_horizon: Color,
    pub fog_density: f32,
    /// Distance avant laquelle il n'y a pas de brouillard.
    pub fog_start: f32,

    /// 0 = soleil normal, 1 = éclipse (disque noir entouré d'une couronne lumineuse).
    pub eclipse: f32,
    /// Rayon angulaire du disque solaire (radians).
    pub sun_size: f32,
    /// Intensité des nuages tourbillonnants autour du soleil (0 = aucun).
    pub sky_swirl: f32,
    pub cloud_color: Color,

    /// Brume épaisse et colorée sous une altitude (vapeurs de lave).
    pub haze_color: Color,
    pub haze_top: f32,
    /// 0 = pas de brume.
    pub haze_density: f32,

    /// Étalonnage final : saturation (1 = neutre), contraste (1 = neutre), exposition.
    pub saturation: f32,
    pub contrast: f32,
    pub exposure: f32,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            sun_direction: Vec3::new(0.45, 0.75, 0.35).normalize(),
            sun_color: Color::hex(0xfff0d8),
            sun_intensity: 1.25,
            ambient_sky: Color::hex(0x9ec3e6).scale(0.55),
            ambient_ground: Color::hex(0x8a7a62).scale(0.35),
            sky_zenith: Color::hex(0x3f74c4),
            sky_horizon: Color::hex(0xcfe3ef),
            fog_density: 0.009,
            fog_start: 25.0,
            eclipse: 0.0,
            sun_size: 0.04,
            sky_swirl: 0.0,
            cloud_color: Color::WHITE,
            haze_color: Color::BLACK,
            haze_top: 0.0,
            haze_density: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            exposure: 1.0,
        }
    }
}

/// Qualité du rendu : chaque effet peut être coupé pour gagner des images par seconde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// Ombres portées : 0 = aucune, 1 = basses, 2 = moyennes, 3 = hautes.
    pub shadows: u32,
    /// Assombrit les coins et les contacts.
    pub ambient_occlusion: bool,
    /// Halo des surfaces lumineuses.
    pub bloom: bool,
    /// Rayons autour du soleil (demande `bloom`).
    pub god_rays: bool,
    /// Relief et usure des matières.
    pub textures: bool,
    /// Taille de l'image 3D par rapport à la fenêtre (0.5 à 1). L'interface reste nette.
    pub render_scale: f32,
}

impl Default for Quality {
    fn default() -> Self {
        Self { shadows: 2, ambient_occlusion: true, bloom: true, god_rays: true, textures: true, render_scale: 1.0 }
    }
}

/// Objet immobile du décor, voir `Context::set_static_scene`.
#[derive(Clone, Copy, Debug)]
pub struct StaticProp {
    pub mesh: MeshId,
    pub transform: Mat4,
    pub tint: Color,
    pub emissive: f32,
    /// Dessiné seulement si `Frame::draw_static_scene` demande au moins ce niveau.
    pub detail: u8,
}

/// Lumière ponctuelle (feu, lave, flash du canon…).
#[derive(Clone, Copy, Debug)]
pub struct PointLight {
    pub position: Vec3,
    pub color: Color,
    pub intensity: f32,
    /// Portée : la lumière s'éteint à cette distance.
    pub radius: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct DrawCmd {
    pub mesh: MeshId,
    pub model: Mat4,
    /// RGB = teinte, A = émissif (0 = éclairé normalement, 1 = ignore la lumière).
    pub tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct UiVertex {
    pub position: [f32; 2],
    pub color: [f32; 4],
}

/// Ce que le jeu demande d'afficher pour l'image en cours (rempli dans `Game::render`).
pub struct Frame {
    pub camera: Camera,
    pub environment: Environment,
    /// Champ de vision vertical (radians) utilisé pour l'arme en main.
    pub viewmodel_fov_y: f32,
    pub(crate) static_detail: Option<u8>,
    pub(crate) draws: Vec<DrawCmd>,
    pub(crate) viewmodel_draws: Vec<DrawCmd>,
    pub(crate) lines: Vec<LineVertex>,
    pub(crate) ui: Vec<UiVertex>,
    pub(crate) lights: Vec<PointLight>,
    pub(crate) screen_size: Vec2,
    pub(crate) time: f32,
}

impl Frame {
    pub(crate) fn new() -> Self {
        Self {
            camera: Camera::default(),
            environment: Environment::default(),
            viewmodel_fov_y: 75f32.to_radians(),
            static_detail: None,
            draws: Vec::new(),
            viewmodel_draws: Vec::new(),
            lines: Vec::new(),
            ui: Vec::new(),
            lights: Vec::new(),
            screen_size: Vec2::ONE,
            time: 0.0,
        }
    }

    /// Vide les listes (la caméra et l'environnement sont conservés).
    pub(crate) fn begin(&mut self, screen_size: Vec2, time: f32) {
        self.static_detail = None;
        self.draws.clear();
        self.viewmodel_draws.clear();
        self.lines.clear();
        self.ui.clear();
        self.lights.clear();
        self.screen_size = screen_size;
        self.time = time;
    }

    /// Taille de la fenêtre en pixels.
    pub fn screen_size(&self) -> Vec2 {
        self.screen_size
    }

    /// Ajoute une lumière ponctuelle pour cette image. Les plus proches de la caméra
    /// sont gardées (24 au maximum).
    pub fn point_light(&mut self, position: Vec3, color: Color, intensity: f32, radius: f32) {
        if intensity > 0.0 && radius > 0.0 {
            self.lights.push(PointLight { position, color, intensity, radius });
        }
    }

    /// Rectangle d'interface avec une couleur par coin (haut-gauche, haut-droit, bas-droit, bas-gauche).
    /// Pratique pour les dégradés (vignette, barres…).
    pub fn ui_gradient(&mut self, x: f32, y: f32, w: f32, h: f32, colors: [Color; 4]) {
        let s = self.screen_size;
        let to_ndc = |px: f32, py: f32| [px / s.x * 2.0 - 1.0, 1.0 - py / s.y * 2.0];
        let p = [to_ndc(x, y), to_ndc(x + w, y), to_ndc(x + w, y + h), to_ndc(x, y + h)];
        for i in [0, 1, 2, 0, 2, 3] {
            self.ui.push(UiVertex { position: p[i], color: colors[i].to_array() });
        }
    }

    /// Assombrit les bords de l'écran. `strength` de 0 à 1, `color` = teinte du bord.
    pub fn vignette(&mut self, strength: f32, color: Color) {
        let s = self.screen_size;
        let edge = color.with_alpha(strength.clamp(0.0, 1.0));
        let clear = color.with_alpha(0.0);
        let (bw, bh) = (s.x * 0.28, s.y * 0.32);
        self.ui_gradient(0.0, 0.0, bw, s.y, [edge, clear, clear, edge]);
        self.ui_gradient(s.x - bw, 0.0, bw, s.y, [clear, edge, edge, clear]);
        self.ui_gradient(0.0, 0.0, s.x, bh, [edge, edge, clear, clear]);
        self.ui_gradient(0.0, s.y - bh, s.x, bh, [clear, clear, edge, edge]);
    }

    /// Dessine un mesh. `tint` multiplie les couleurs des sommets.
    pub fn draw(&mut self, mesh: MeshId, transform: impl Into<Mat4>, tint: Color) {
        self.draw_emissive(mesh, transform, tint, 0.0);
    }

    /// Affiche le décor fixe, jusqu'au niveau de détail `detail`.
    pub fn draw_static_scene(&mut self, detail: u8) {
        self.static_detail = Some(detail);
    }

    /// Dessine un mesh partiellement « lumineux » (`emissive` de 0 à 1).
    pub fn draw_emissive(&mut self, mesh: MeshId, transform: impl Into<Mat4>, tint: Color, emissive: f32) {
        self.draws.push(DrawCmd {
            mesh,
            model: transform.into(),
            tint: [tint.r, tint.g, tint.b, emissive.clamp(0.0, 1.0)],
        });
    }

    /// Dessine un mesh par-dessus le monde (arme en main) : il ne rentre jamais dans les murs.
    pub fn draw_viewmodel(&mut self, mesh: MeshId, transform: impl Into<Mat4>, tint: Color, emissive: f32) {
        self.viewmodel_draws.push(DrawCmd {
            mesh,
            model: transform.into(),
            tint: [tint.r, tint.g, tint.b, emissive.clamp(0.0, 1.0)],
        });
    }

    /// Ligne 3D (debug, traçantes…). L'alpha de la couleur est respecté.
    pub fn line(&mut self, a: Vec3, b: Vec3, color: Color) {
        let c = color.to_array();
        self.lines.push(LineVertex { position: a.to_array(), color: c });
        self.lines.push(LineVertex { position: b.to_array(), color: c });
    }

    pub fn aabb(&mut self, aabb: &Aabb, color: Color) {
        let c = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { aabb.min.x } else { aabb.max.x },
                if i & 2 == 0 { aabb.min.y } else { aabb.max.y },
                if i & 4 == 0 { aabb.min.z } else { aabb.max.z },
            )
        };
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    self.line(c(i), c(i | bit), color);
                }
            }
        }
    }

    /// Petite croix 3D (marquer un point).
    pub fn cross(&mut self, p: Vec3, size: f32, color: Color) {
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            self.line(p - axis * size, p + axis * size, color);
        }
    }

    /// Rectangle d'interface, en pixels depuis le coin haut-gauche.
    pub fn ui_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let s = self.screen_size;
        let to_ndc = |px: f32, py: f32| [px / s.x * 2.0 - 1.0, 1.0 - py / s.y * 2.0];
        let c = color.to_array();
        let (p0, p1, p2, p3) = (to_ndc(x, y), to_ndc(x + w, y), to_ndc(x + w, y + h), to_ndc(x, y + h));
        for p in [p0, p1, p2, p0, p2, p3] {
            self.ui.push(UiVertex { position: p, color: c });
        }
    }

    /// Rectangle d'interface centré sur (cx, cy).
    pub fn ui_rect_centered(&mut self, cx: f32, cy: f32, w: f32, h: f32, color: Color) {
        self.ui_rect(cx - w * 0.5, cy - h * 0.5, w, h, color);
    }

    /// Écrit du texte (police pixel 5×7). `size` = taille d'un pixel de police, en pixels écran.
    /// Le coin haut-gauche du texte est en (x, y). Renvoie la largeur dessinée.
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        let (mut cx, mut cy) = (x, y);
        for ch in text.chars() {
            if ch == '\n' {
                cx = x;
                cy += font::LINE_HEIGHT * size;
                continue;
            }
            let g = font::glyph(ch);
            for (row, bits) in g.iter().enumerate() {
                // On fusionne les pixels allumés consécutifs en un seul rectangle.
                let mut col = 0;
                while col < font::GLYPH_W {
                    if bits & (0x10 >> col) != 0 {
                        let start = col;
                        while col < font::GLYPH_W && bits & (0x10 >> col) != 0 {
                            col += 1;
                        }
                        self.ui_rect(
                            cx + start as f32 * size,
                            cy + row as f32 * size,
                            (col - start) as f32 * size,
                            size,
                            color,
                        );
                    } else {
                        col += 1;
                    }
                }
            }
            cx += font::ADVANCE * size;
        }
        Self::text_width(text, size)
    }

    /// Texte avec une ombre portée (plus lisible sur le décor).
    pub fn text_shadowed(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        let o = (size * 0.5).max(1.0);
        self.text(x + o, y + o, size, Color::BLACK.with_alpha(color.a * 0.6), text);
        self.text(x, y, size, color, text)
    }

    /// Largeur en pixels d'un texte pour une taille donnée.
    pub fn text_width(text: &str, size: f32) -> f32 {
        font::text_width(text) * size
    }

    /// Hauteur en pixels d'une ligne de texte.
    pub fn text_height(size: f32) -> f32 {
        font::GLYPH_H as f32 * size
    }
}

/// Statistiques de la dernière image rendue.
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderStats {
    pub draw_calls: u32,
    pub instances: u32,
    pub triangles: u64,
    pub culled: u32,
    /// Temps processeur de l'image précédente (jeu + rendu, sans l'attente de l'écran), en ms.
    pub cpu_ms: f32,
}
