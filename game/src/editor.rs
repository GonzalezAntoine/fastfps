//! Éditeur de cartes en jeu.
//!
//! - On vole librement (touches de déplacement, Saut = monter, Accroupi = descendre, Sprint = vite).
//! - Clic gauche : poser l'objet (aperçu en vert) ; clic droit : supprimer l'objet visé (rouge) ;
//!   clic molette : copier l'objet visé (type, taille, rotation, matériau).
//! - Molette : changer d'objet ; R : tourner ; Retour arrière : annuler ; F5 : tester.
//! - Tab ou Échap : panneau d'outils (taille, matériau, grille, sauvegarde…).
//!
//! Les objets se posent contre la surface visée et s'alignent sur la grille.

use fastfps_engine::prelude::*;
use fastfps_engine::ui::Theme;

use crate::custom::{half_extents, Kind, Kit, MapData, Object, MATERIALS};
use crate::settings::{Action, Settings};

const GRIDS: [f32; 4] = [0.25, 0.5, 1.0, 2.0];
const UNDO_MAX: usize = 200;
const REACH: f32 = 80.0;

/// Sons demandés par l'éditeur (joués par le jeu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdSound {
    Place,
    Delete,
    Undo,
    Rotate,
    Select,
    Save,
    Click,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorAction {
    None,
    Test,
    Quit,
}

/// Meshes du jeu dont l'éditeur a besoin pour dessiner les cibles.
pub struct EyeMeshes {
    pub body: MeshId,
    pub iris: MeshId,
}

pub struct Editor {
    pub map: MapData,
    world: CollisionWorld,
    pub camera: Camera,
    kind: usize,
    sizes: [Vec3; 9],
    rot: u8,
    material: usize,
    grid: usize,
    undo: Vec<MapData>,
    pub panel: bool,
    ui: UiState,
    dirty: bool,
    message: Option<(String, f32)>,
    hover: Option<usize>,
    ghost: Option<Object>,
    /// Tests de capture : ne pas ouvrir le panneau quand la souris n'est pas capturée.
    pub capture_mode: bool,
    /// Sons à jouer (vidé par le jeu chaque image).
    pub sounds: Vec<EdSound>,
}

fn snap(v: f32, g: f32) -> f32 {
    (v / g).round() * g
}

/// Pose un objet contre la surface (point, normale), aligné sur la grille.
pub fn place(kind: Kind, size: Vec3, rot: u8, material: u8, point: Vec3, normal: Vec3, grid: f32) -> Object {
    let half = half_extents(kind, size, rot);
    let n = normal.abs();
    let axis = if n.x >= n.y && n.x >= n.z { 0 } else if n.y >= n.z { 1 } else { 2 };
    let sign = normal[axis].signum();
    let mut c = point;
    for a in 0..3 {
        if a == axis {
            c[a] = snap(point[a], grid) + sign * half[a];
        } else {
            c[a] = snap(point[a] - half[a], grid) + half[a];
        }
    }
    Object { kind, center: c, size, rot, material }
}

impl Editor {
    pub fn new(map: MapData, kit: &Kit) -> Self {
        let camera = Camera {
            position: map.spawn + vec3(0.0, 4.0, 8.0),
            yaw: map.spawn_yaw,
            pitch: -0.3,
            ..Camera::default()
        };
        let mut sizes = [Vec3::ONE; 9];
        for (i, k) in Kind::ALL.iter().enumerate() {
            sizes[i] = k.default_size();
        }
        let mut e = Self {
            map,
            world: CollisionWorld::new(),
            camera,
            kind: 0,
            sizes,
            rot: 0,
            material: 0,
            grid: 2,
            undo: Vec::new(),
            panel: false,
            ui: UiState::default(),
            dirty: false,
            message: None,
            hover: None,
            ghost: None,
            capture_mode: false,
            sounds: Vec::new(),
        };
        e.rebuild(kit);
        e
    }

    fn kind(&self) -> Kind {
        Kind::ALL[self.kind]
    }

    /// Reconstruit le monde de sélection après une modification.
    fn rebuild(&mut self, kit: &Kit) {
        let mut w = CollisionWorld::new();
        for (i, o) in self.map.objects.iter().enumerate() {
            let user = i as u64;
            match o.kind {
                Kind::Block | Kind::Ramp | Kind::Pillar | Kind::Lava => {
                    w.add_mesh(&kit.unit(o.kind).0, o.transform(), user);
                }
                Kind::Shrine => {
                    w.add_mesh(&kit.shrine.0, o.transform(), user);
                }
                _ => {
                    let box_t = Mat4::from_scale_rotation_translation(o.half_extents() * 2.0, Quat::IDENTITY, o.center);
                    w.add_mesh(&kit.cube.0, box_t, user);
                }
            }
        }
        self.world = w;
    }

    fn checkpoint(&mut self) {
        self.undo.push(self.map.clone());
        if self.undo.len() > UNDO_MAX {
            self.undo.remove(0);
        }
        self.dirty = true;
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), 2.5));
    }

    pub fn save(&mut self) {
        match self.map.save() {
            Ok(()) => {
                self.dirty = false;
                self.sounds.push(EdSound::Save);
                self.toast("Carte sauvegardee");
            }
            Err(e) => self.toast(format!("Echec de la sauvegarde : {e}")),
        }
    }

    fn undo(&mut self, kit: &Kit) {
        if let Some(prev) = self.undo.pop() {
            self.sounds.push(EdSound::Undo);
            self.map = prev;
            self.dirty = true;
            self.rebuild(kit);
            self.toast("Annule");
        }
    }

    /// Calcule l'aperçu et l'objet visé depuis la caméra.
    fn aim(&mut self) {
        let ray = self.camera.ray();
        let hit = self.world.raycast(&ray, REACH);
        self.hover = hit.map(|h| h.user as usize);
        let (point, normal) = match hit {
            Some(h) => (h.point, h.normal),
            None if ray.direction.y < -0.02 => {
                // Plan de construction y = 0
                let t = -ray.origin.y / ray.direction.y;
                if t > 0.0 && t < REACH {
                    (ray.at(t), Vec3::Y)
                } else {
                    (ray.at(10.0), Vec3::Y)
                }
            }
            None => (ray.at(10.0), Vec3::Y),
        };
        let g = GRIDS[self.grid];
        self.ghost = Some(place(self.kind(), self.sizes[self.kind], self.rot, self.material as u8, point, normal, g));
    }

    /// Une image d'édition (panneau fermé). Le panneau est géré dans `draw_panel`.
    pub fn update(&mut self, ctx: &mut Context, settings: &Settings, kit: &Kit) -> EditorAction {
        let dt = ctx.time().delta();
        if let Some((_, t)) = &mut self.message {
            *t -= dt;
            if *t <= 0.0 {
                self.message = None;
            }
        }
        if self.panel {
            if ctx.cursor_grabbed() {
                ctx.set_cursor_grab(false);
            }
            return EditorAction::None;
        }

        let input = ctx.input();
        if input.key_pressed(KeyCode::Tab) || input.key_pressed(KeyCode::Escape) {
            self.panel = true;
            ctx.set_cursor_grab(false);
            return EditorAction::None;
        }
        if !ctx.cursor_grabbed() && !self.capture_mode {
            // Focus perdu : on ouvre le panneau plutôt que de bouger à l'aveugle.
            if input.mouse_pressed(MouseButton::Left) {
                ctx.set_cursor_grab(true);
            } else {
                self.panel = true;
            }
            return EditorAction::None;
        }
        if input.key_pressed(KeyCode::F5) {
            return EditorAction::Test;
        }

        // Caméra libre
        let d = input.mouse_delta() * settings.radians_per_count();
        let pitch_sign = if settings.invert_y { 1.0 } else { -1.0 };
        self.camera.rotate(d.x, d.y * pitch_sign);
        let axis = |neg: Action, pos: Action| (settings.down(input, pos) as i32 - settings.down(input, neg) as i32) as f32;
        let mut wish = self.camera.forward() * axis(Action::Back, Action::Forward)
            + self.camera.right() * axis(Action::Left, Action::Right)
            + Vec3::Y * axis(Action::Crouch, Action::Jump);
        wish = wish.normalize_or_zero();
        let speed = if settings.down(input, Action::Sprint) { 32.0 } else { 12.0 };
        self.camera.position += wish * speed * dt;

        // Choix de l'objet, rotation, annulation
        let scroll = input.scroll_delta();
        if scroll.abs() > 0.01 {
            let n = Kind::ALL.len() as i32;
            self.kind = ((self.kind as i32 - scroll.signum() as i32).rem_euclid(n)) as usize;
            self.sounds.push(EdSound::Select);
        }
        if input.key_pressed(KeyCode::KeyR) {
            self.rot = (self.rot + 1) % 4;
            self.sounds.push(EdSound::Rotate);
        }
        if input.key_pressed(KeyCode::Backspace) {
            self.undo(kit);
        }

        self.aim();

        // Poser / supprimer / copier
        if input.mouse_pressed(MouseButton::Left) {
            if let Some(ghost) = self.ghost {
                self.checkpoint();
                if ghost.kind == Kind::Spawn {
                    self.map.spawn = ghost.center - Vec3::Y * (ghost.half_extents().y - 0.05);
                    self.map.spawn_yaw = self.camera.yaw;
                    self.toast("Point de depart deplace");
                } else {
                    self.map.objects.push(ghost);
                }
                self.sounds.push(EdSound::Place);
                self.rebuild(kit);
            }
        } else if input.mouse_pressed(MouseButton::Right) {
            if let Some(i) = self.hover {
                self.checkpoint();
                self.map.objects.remove(i);
                self.sounds.push(EdSound::Delete);
                self.rebuild(kit);
                self.aim();
            }
        } else if input.mouse_pressed(MouseButton::Middle) {
            if let Some(o) = self.hover.and_then(|i| self.map.objects.get(i)).copied() {
                self.kind = Kind::ALL.iter().position(|k| *k == o.kind).unwrap_or(0);
                if o.kind.sizable() {
                    self.sizes[self.kind] = o.size;
                }
                self.rot = o.rot;
                self.material = o.material as usize;
                self.toast(format!("Copie : {}", o.kind.label()));
                self.sounds.push(EdSound::Select);
            }
        }
        EditorAction::None
    }

    pub fn render(&self, frame: &mut Frame, kit: &Kit, eyes: &EyeMeshes, t: f32) {
        frame.camera = self.camera;

        // Objets de la carte
        let mut lowest = self.map.spawn.y;
        for (i, o) in self.map.objects.iter().enumerate() {
            lowest = lowest.min(o.aabb().min.y);
            draw_object(frame, kit, eyes, o, t, None);
            if Some(i) == self.hover {
                frame.aabb(&o.aabb().expanded(0.04), Color::hex(0xff4040));
            }
            if o.kind == Kind::Checkpoint {
                frame.point_light(o.origin() + Vec3::Y * 2.4, Color::hex(0xff6a2a), 2.0, 11.0);
            }
        }
        // Mer de lave sous la carte
        frame.draw_emissive(kit.sea, Mat4::from_translation(vec3(self.camera.position.x, lowest - 20.0, self.camera.position.z)), Color::WHITE, 1.0);

        // Point de départ : silhouette verte + flèche
        let s = self.map.spawn;
        let green = Color::hex(0x5dff7a);
        frame.draw_emissive(kit.cube.1, Mat4::from_scale_rotation_translation(vec3(0.5, 1.8, 0.5), Quat::IDENTITY, s + Vec3::Y * 0.9), green, 0.6);
        let fwd = Camera { yaw: self.map.spawn_yaw, pitch: 0.0, ..Camera::default() }.flat_forward();
        frame.line(s + Vec3::Y * 1.6, s + Vec3::Y * 1.6 + fwd * 2.0, green);
        frame.cross(s + Vec3::Y * 1.6 + fwd * 2.0, 0.2, green);

        // Aperçu + grille
        if let Some(g) = self.ghost {
            let col = if g.kind == Kind::Spawn { green } else { Color::hex(0x7dffb0) };
            draw_object(frame, kit, eyes, &g, t, Some(col));
            frame.aabb(&g.aabb(), col);
            let step = GRIDS[self.grid].max(1.0);
            let base = g.aabb().min.y + 0.01;
            let (cx, cz) = (snap(g.center.x, step), snap(g.center.z, step));
            let grid_col = Color::WHITE.with_alpha(0.12);
            for i in -8..=8 {
                let o = i as f32 * step;
                let r = 8.0 * step;
                frame.line(vec3(cx + o, base, cz - r), vec3(cx + o, base, cz + r), grid_col);
                frame.line(vec3(cx - r, base, cz + o), vec3(cx + r, base, cz + o), grid_col);
            }
        }
    }

    /// Bandeau d'aide quand le panneau est fermé.
    pub fn draw_hud(&self, frame: &mut Frame) {
        let screen = frame.screen_size();
        let k = (screen.y / 720.0).max(0.75);
        let font = (2.0 * k).round().max(1.0);
        let c = screen * 0.5;
        frame.ui_rect_centered(c.x, c.y, 2.0 * k, 12.0 * k, Color::WHITE);
        frame.ui_rect_centered(c.x, c.y, 12.0 * k, 2.0 * k, Color::WHITE);

        let kind = self.kind();
        let size = self.sizes[self.kind];
        let what = if kind.sizable() {
            format!("{}  {}x{}x{}", kind.label(), fmt(size.x), fmt(size.y), fmt(size.z))
        } else {
            kind.label().to_string()
        };
        let lines = [
            format!("EDITEUR - {}{}", self.map.name, if self.dirty { " *" } else { "" }),
            format!("Objet : {what}   (molette)"),
            format!("Rotation {}°  (R)    Grille {}", self.rot as u32 * 90, fmt(GRIDS[self.grid])),
            "Clic G : poser   Clic D : supprimer   Clic molette : copier".to_string(),
            "Retour arriere : annuler   F5 : tester   Tab : outils".to_string(),
        ];
        let h = lines.len() as f32 * 19.0 * k + 14.0 * k;
        let w = lines.iter().map(|l| Frame::text_width(l, font)).fold(0.0, f32::max) + 24.0 * k;
        frame.ui_rect(10.0 * k, 10.0 * k, w, h, Color::hex(0x0c0809).with_alpha(0.75));
        for (i, l) in lines.iter().enumerate() {
            let color = if i == 0 { Color::hex(0xd8261a) } else { Color::hex(0xe8dcc4) };
            frame.text(22.0 * k, (18.0 + i as f32 * 19.0) * k, font, color, l);
        }
        self.draw_toast(frame, k, font);
    }

    fn draw_toast(&self, frame: &mut Frame, k: f32, font: f32) {
        if let Some((msg, t)) = &self.message {
            let screen = frame.screen_size();
            let w = Frame::text_width(msg, font);
            let a = t.min(1.0);
            let y = screen.y - 80.0 * k;
            frame.ui_rect(screen.x * 0.5 - w * 0.5 - 12.0 * k, y - 8.0 * k, w + 24.0 * k, 30.0 * k, Color::hex(0x0c0809).with_alpha(0.8 * a));
            frame.text(screen.x * 0.5 - w * 0.5, y, font, Color::hex(0xffc94a).with_alpha(a), msg);
        }
    }

    /// Panneau d'outils (souris libre).
    pub fn draw_panel(&mut self, input: &Input, frame: &mut Frame, kit: &Kit) -> EditorAction {
        let close = input.key_pressed(KeyCode::Tab) || input.key_pressed(KeyCode::Escape);
        let mut action = EditorAction::None;

        let mut ui_state = std::mem::take(&mut self.ui);
        let mut ui = Ui::new(&mut ui_state, input, frame);
        ui.theme = theme();
        let screen = ui.screen();
        let panel = Rect::new(ui.px(12.0), ui.px(12.0), ui.px(400.0), screen.y - ui.px(24.0));
        ui.panel(panel);
        let pad = ui.px(16.0);
        let x = panel.x + pad;
        let w = panel.w - 2.0 * pad;
        let mut y = panel.y + pad;
        let title = ui.font(3.0);
        let name = format!("{}{}", self.map.name, if self.dirty { " *" } else { "" });
        ui.text(x, y, title, ui.theme.accent, &name);
        y += Frame::text_height(title) + ui.px(14.0);

        // Types d'objets (2 colonnes)
        let (bh, gap) = (ui.px(32.0), ui.px(6.0));
        let bw = (w - gap) * 0.5;
        for (i, k) in Kind::ALL.iter().enumerate() {
            let r = Rect::new(x + (i % 2) as f32 * (bw + gap), y + (i / 2) as f32 * (bh + gap), bw, bh);
            if ui.button(r, k.label()) {
                self.kind = i;
            }
            if i == self.kind {
                let t = ui.px(2.0).max(1.0);
                ui.border(r, t, ui.theme.accent);
            }
        }
        y += ((Kind::ALL.len() + 1) / 2) as f32 * (bh + gap) + ui.px(8.0);

        let label_w = ui.px(110.0);
        let size = ui.font(2.0);
        let row = |y: f32| (Rect::new(x, y, label_w, bh), Rect::new(x + label_w, y, w - label_w, bh));
        let g = GRIDS[self.grid];
        if self.kind().sizable() {
            for (axis, name) in ["Largeur X", "Hauteur Y", "Profond. Z"].iter().enumerate() {
                let (l, r) = row(y);
                ui.label(l, name, size, ui.theme.text, Align::Left);
                let mut v = self.sizes[self.kind][axis];
                let text = fmt(v);
                if ui.slider(100 + axis as u64, r, &mut v, g.max(0.25), 40.0, g, &text) {
                    self.sizes[self.kind][axis] = v;
                }
                y += bh + gap;
            }
            if self.kind() != Kind::Lava {
                let (l, r) = row(y);
                ui.label(l, "Materiau", size, ui.theme.text, Align::Left);
                let names: Vec<&str> = MATERIALS.iter().map(|m| m.0).collect();
                ui.choice(r, &names, &mut self.material);
                y += bh + gap;
            }
        }
        let (l, r) = row(y);
        ui.label(l, "Rotation", size, ui.theme.text, Align::Left);
        let mut rot = self.rot as usize;
        if ui.choice(r, &["0°", "90°", "180°", "270°"], &mut rot) {
            self.rot = rot as u8;
        }
        y += bh + gap;
        let (l, r) = row(y);
        ui.label(l, "Grille", size, ui.theme.text, Align::Left);
        ui.choice(r, &["0.25 m", "0.5 m", "1 m", "2 m"], &mut self.grid);
        y += bh + gap + ui.px(6.0);

        let targets = self.map.target_count();
        let cps = self.map.objects.iter().filter(|o| o.kind == Kind::Checkpoint).count();
        let stats = format!("{} objets   {} cibles   {} checkpoints", self.map.objects.len(), targets, cps);
        ui.text(x, y, size, ui.theme.text_dim, &stats);
        y += ui.px(22.0);
        if targets == 0 {
            ui.text(x, y, size, Color::hex(0xffc94a), "Ajoute des cibles pour terminer la carte !");
        }

        // Boutons du bas
        let fb = ui.px(38.0);
        let mut by = panel.y + panel.h - pad - 4.0 * fb - 3.0 * gap;
        let resume = ui.button(Rect::new(x, by, w, fb), "Reprendre (Tab)");
        by += fb + gap;
        let half = (w - gap) * 0.5;
        let do_save = ui.button(Rect::new(x, by, half, fb), "Sauvegarder");
        let do_undo = ui.button(Rect::new(x + half + gap, by, half, fb), "Annuler");
        by += fb + gap;
        if ui.button(Rect::new(x, by, w, fb), "Tester la carte (F5)") || input.key_pressed(KeyCode::F5) {
            action = EditorAction::Test;
        }
        by += fb + gap;
        if ui.button(Rect::new(x, by, w, fb), "Quitter l'editeur") {
            action = EditorAction::Quit;
        }

        if resume || close {
            self.panel = false;
        }
        drop(ui);
        for _ in 0..ui_state.take_clicks().min(1) {
            self.sounds.push(EdSound::Click);
        }
        self.ui = ui_state;
        if do_save {
            self.save();
        }
        if do_undo {
            self.undo(kit);
        }
        let k = (screen.y / 720.0).max(0.75);
        let font = (2.0 * k).round().max(1.0);
        self.draw_toast(frame, k, font);
        if action != EditorAction::None {
            self.panel = false;
        }
        action
    }
}

/// Dessine un objet (teinté s'il s'agit de l'aperçu).
fn draw_object(frame: &mut Frame, kit: &Kit, eyes: &EyeMeshes, o: &Object, t: f32, ghost: Option<Color>) {
    let tr = o.transform();
    let (tint, emissive) = match ghost {
        Some(c) => (c, 0.55),
        None => o.color(),
    };
    match o.kind {
        Kind::Block | Kind::Ramp | Kind::Pillar | Kind::Lava => frame.draw_emissive(kit.unit(o.kind).1, tr, tint, emissive),
        Kind::Shrine => {
            frame.draw_emissive(kit.shrine.1, tr, if ghost.is_some() { tint } else { Color::WHITE }, if ghost.is_some() { 0.55 } else { 0.0 });
            frame.draw_emissive(kit.shrine_runes, tr, Color::WHITE, 0.9);
        }
        Kind::Pad => {
            frame.draw_emissive(kit.pad.1, tr, if ghost.is_some() { tint } else { Color::WHITE }, if ghost.is_some() { 0.55 } else { 0.0 });
            frame.draw_emissive(kit.pad_glow, tr, Color::hex(0xff3a1a), 0.8);
        }
        Kind::Checkpoint => {
            frame.draw_emissive(kit.brazier, tr, if ghost.is_some() { tint } else { Color::WHITE }, if ghost.is_some() { 0.55 } else { 0.0 });
            let f = 0.9 + 0.1 * (t * 11.0).sin();
            let flame = Mat4::from_scale_rotation_translation(vec3(1.0, f, 1.0), Quat::from_rotation_y(t * 2.0), o.origin() + Vec3::Y * 1.75);
            frame.draw_emissive(kit.flame, flame, Color::WHITE, 1.0);
        }
        Kind::Target | Kind::Spawn => {}
    }
    if let Some(p) = o.target_position() {
        let m = Mat4::from_rotation_translation(Quat::from_rotation_y(t), p);
        frame.draw_emissive(eyes.body, m, if ghost.is_some() { tint } else { Color::WHITE }, 0.1);
        frame.draw_emissive(eyes.iris, m, Color::hex(0xff3b1f), 0.9);
    }
    if o.kind == Kind::Spawn && ghost.is_some() {
        frame.draw_emissive(kit.cube.1, Mat4::from_scale_rotation_translation(vec3(0.5, 1.8, 0.5), Quat::IDENTITY, o.center), tint, 0.55);
    }
}

fn fmt(v: f32) -> String {
    if (v - v.round()).abs() < 0.001 { format!("{}", v.round() as i32) } else { format!("{v:.2}").trim_end_matches('0').to_string() }
}

fn theme() -> Theme {
    Theme {
        panel: Color::hex(0x0c0809).with_alpha(0.94),
        border: Color::hex(0x3a1414),
        text: Color::hex(0xe8dcc4),
        text_dim: Color::hex(0x9a8a78),
        accent: Color::hex(0xd8261a),
        widget: Color::hex(0x1c1214),
        widget_hover: Color::hex(0x2c1a1c),
        widget_active: Color::hex(0x40242a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_sur_le_dessus_d_un_bloc() {
        // Visé : dessus d'un bloc à y = 0, normale vers le haut
        let o = place(Kind::Block, vec3(4.0, 1.0, 4.0), 0, 0, vec3(0.3, 0.0, 0.2), Vec3::Y, 1.0);
        assert_eq!(o.center, vec3(0.0, 0.5, 0.0));
        assert_eq!(o.aabb().min.y, 0.0);
    }

    #[test]
    fn pose_contre_un_mur() {
        // Visé : face +X d'un mur en x = 5
        let o = place(Kind::Block, vec3(2.0, 3.0, 1.0), 0, 0, vec3(5.0, 1.6, 2.2), Vec3::X, 0.5);
        assert_eq!(o.aabb().min.x, 5.0);
        assert!((o.center.y - 1.5).abs() < 1e-5 && (o.center.z - 2.0).abs() < 1e-5, "{}", o.center);
    }

    #[test]
    fn la_rotation_echange_largeur_et_profondeur() {
        let o = place(Kind::Block, vec3(6.0, 1.0, 2.0), 1, 0, Vec3::ZERO, Vec3::Y, 1.0);
        assert_eq!(o.half_extents(), vec3(1.0, 0.5, 3.0));
    }
}
