//! Interface « immédiate » : on décrit les widgets à chaque image dans `Game::render`,
//! ils renvoient `true` quand l'utilisateur interagit.
//!
//! ```ignore
//! let mut ui = Ui::new(&mut self.ui_state, ctx.input(), frame);
//! if ui.button(Rect::new(100.0, 100.0, 200.0, 40.0), "Jouer") { /* ... */ }
//! ui.slider(1, rect, &mut self.volume, 0.0, 1.0, 0.05, &format!("{:.0}%", self.volume * 100.0));
//! ```
//! Toutes les coordonnées sont en pixels ; `ui.px(v)` adapte une valeur pensée pour 720p.

use glam::Vec2;

use crate::color::Color;
use crate::input::Input;
use crate::render::Frame;
use crate::MouseButton;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Rectangle de taille (w, h) centré sur `c`.
    pub fn centered(c: Vec2, w: f32, h: f32) -> Self {
        Self::new(c.x - w * 0.5, c.y - h * 0.5, w, h)
    }

    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }

    pub fn center(&self) -> Vec2 {
        Vec2::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    pub fn shrink(&self, m: f32) -> Rect {
        Rect::new(self.x + m, self.y + m, (self.w - 2.0 * m).max(0.0), (self.h - 2.0 * m).max(0.0))
    }

    /// Partie gauche de largeur `w`.
    pub fn left(&self, w: f32) -> Rect {
        Rect::new(self.x, self.y, w.min(self.w), self.h)
    }

    /// Partie droite de largeur `w`.
    pub fn right(&self, w: f32) -> Rect {
        let w = w.min(self.w);
        Rect::new(self.x + self.w - w, self.y, w, self.h)
    }
}

/// Couleurs de l'interface.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub panel: Color,
    pub border: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    pub widget: Color,
    pub widget_hover: Color,
    pub widget_active: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            panel: Color::hex(0x10141c).with_alpha(0.97),
            border: Color::hex(0x2c3442),
            text: Color::hex(0xeef2f7),
            text_dim: Color::hex(0x8d97a8),
            accent: Color::hex(0xff8a3d),
            widget: Color::hex(0x1e2530),
            widget_hover: Color::hex(0x2a3341),
            widget_active: Color::hex(0x384356),
        }
    }
}

/// État conservé entre les images (slider en cours de glissement…).
#[derive(Default, Debug)]
pub struct UiState {
    active: Option<u64>,
    clicks: u32,
}

impl UiState {
    /// Nombre de clics sur des widgets depuis le dernier appel (pour jouer un son).
    pub fn take_clicks(&mut self) -> u32 {
        std::mem::take(&mut self.clicks)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Ui<'a> {
    pub frame: &'a mut Frame,
    input: &'a Input,
    state: &'a mut UiState,
    pub theme: Theme,
    /// Facteur d'échelle (1.0 en 720p).
    pub scale: f32,
}

impl<'a> Ui<'a> {
    pub fn new(state: &'a mut UiState, input: &'a Input, frame: &'a mut Frame) -> Self {
        let scale = (frame.screen_size().y / 720.0).max(0.5);
        if !input.mouse_down(MouseButton::Left) {
            state.active = None;
        }
        Self { frame, input, state, theme: Theme::default(), scale }
    }

    /// Convertit une valeur pensée pour un écran 720p.
    pub fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// Taille de police (pixel de police) arrondie pour rester nette. `base` = taille en 720p.
    pub fn font(&self, base: f32) -> f32 {
        (base * self.scale).round().max(1.0)
    }

    pub fn screen(&self) -> Vec2 {
        self.frame.screen_size()
    }

    pub fn mouse(&self) -> Vec2 {
        self.input.cursor_position()
    }

    pub fn hovered(&self, r: Rect) -> bool {
        r.contains(self.mouse())
    }

    pub fn clicked(&mut self, r: Rect) -> bool {
        let c = self.hovered(r) && self.input.mouse_pressed(MouseButton::Left);
        if c {
            self.state.clicks += 1;
        }
        c
    }

    // ---- Dessin -----------------------------------------------------------------

    pub fn rect(&mut self, r: Rect, color: Color) {
        self.frame.ui_rect(r.x, r.y, r.w, r.h, color);
    }

    pub fn border(&mut self, r: Rect, thickness: f32, color: Color) {
        let t = thickness;
        self.rect(Rect::new(r.x, r.y, r.w, t), color);
        self.rect(Rect::new(r.x, r.y + r.h - t, r.w, t), color);
        self.rect(Rect::new(r.x, r.y + t, t, r.h - 2.0 * t), color);
        self.rect(Rect::new(r.x + r.w - t, r.y + t, t, r.h - 2.0 * t), color);
    }

    /// Panneau de fond avec bordure.
    pub fn panel(&mut self, r: Rect) {
        self.rect(r, self.theme.panel);
        let t = self.px(1.0).max(1.0);
        self.border(r, t, self.theme.border);
    }

    /// Texte positionné par son coin haut-gauche.
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        self.frame.text(x, y, size, color, text)
    }

    /// Texte aligné et centré verticalement dans `r`.
    pub fn label(&mut self, r: Rect, text: &str, size: f32, color: Color, align: Align) {
        let w = Frame::text_width(text, size);
        let h = Frame::text_height(size);
        let x = match align {
            Align::Left => r.x,
            Align::Center => r.x + (r.w - w) * 0.5,
            Align::Right => r.x + r.w - w,
        };
        self.frame.text(x.round(), (r.y + (r.h - h) * 0.5).round(), size, color, text);
    }

    // ---- Widgets ----------------------------------------------------------------

    fn widget_bg(&mut self, r: Rect, hovered: bool) {
        let c = if hovered { self.theme.widget_hover } else { self.theme.widget };
        self.rect(r, c);
        if hovered {
            let t = self.px(1.0).max(1.0);
            self.border(r, t, self.theme.accent.with_alpha(0.7));
        }
    }

    pub fn button(&mut self, r: Rect, text: &str) -> bool {
        let hovered = self.hovered(r);
        self.widget_bg(r, hovered);
        let size = self.font(2.0);
        let color = if hovered { self.theme.accent } else { self.theme.text };
        self.label(r, text, size, color, Align::Center);
        self.clicked(r)
    }

    /// Onglet : souligné quand sélectionné.
    pub fn tab(&mut self, r: Rect, text: &str, selected: bool) -> bool {
        let hovered = self.hovered(r);
        if hovered && !selected {
            self.rect(r, self.theme.widget_hover);
        }
        let size = self.font(2.0);
        let color = if selected {
            self.theme.accent
        } else if hovered {
            self.theme.text
        } else {
            self.theme.text_dim
        };
        self.label(r, text, size, color, Align::Center);
        if selected {
            let h = self.px(3.0).max(2.0);
            self.rect(Rect::new(r.x, r.y + r.h - h, r.w, h), self.theme.accent);
        }
        self.clicked(r)
    }

    /// Interrupteur Oui / Non. Renvoie `true` si la valeur a changé.
    pub fn toggle(&mut self, r: Rect, value: &mut bool) -> bool {
        let hovered = self.hovered(r);
        self.widget_bg(r, hovered);
        let inner = r.shrink(self.px(4.0));
        let half = Rect::new(if *value { inner.x + inner.w * 0.5 } else { inner.x }, inner.y, inner.w * 0.5, inner.h);
        let knob = if *value { self.theme.accent } else { self.theme.widget_active };
        self.rect(half, knob);
        let size = self.font(2.0);
        let (on_color, off_color) = if *value {
            (Color::hex(0x10141c), self.theme.text_dim)
        } else {
            (self.theme.text_dim, self.theme.text)
        };
        self.label(inner.left(inner.w * 0.5), "NON", size, off_color, Align::Center);
        self.label(inner.right(inner.w * 0.5), "OUI", size, on_color, Align::Center);
        if self.clicked(r) {
            *value = !*value;
            return true;
        }
        false
    }

    /// Curseur horizontal. `id` doit être unique parmi les sliders affichés.
    /// `display` est le texte de la valeur (ex. « 0.80 »). Renvoie `true` si la valeur a changé.
    pub fn slider(
        &mut self,
        id: u64,
        r: Rect,
        value: &mut f32,
        min: f32,
        max: f32,
        step: f32,
        display: &str,
    ) -> bool {
        let value_w = self.px(72.0);
        let track_area = Rect::new(r.x, r.y, r.w - value_w - self.px(8.0), r.h);
        let hovered = self.hovered(track_area);
        if hovered && self.input.mouse_pressed(MouseButton::Left) {
            self.state.active = Some(id);
            self.state.clicks += 1;
        }
        let active = self.state.active == Some(id);

        let mut changed = false;
        if active {
            let t = ((self.mouse().x - track_area.x) / track_area.w).clamp(0.0, 1.0);
            let mut v = min + (max - min) * t;
            if step > 0.0 {
                v = min + ((v - min) / step).round() * step;
            }
            let v = v.clamp(min, max);
            if (v - *value).abs() > f32::EPSILON {
                *value = v;
                changed = true;
            }
        }

        let track_h = self.px(6.0).max(2.0);
        let track = Rect::new(track_area.x, track_area.center().y - track_h * 0.5, track_area.w, track_h);
        self.rect(track, self.theme.widget_active);
        let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
        self.rect(Rect::new(track.x, track.y, track.w * t, track.h), self.theme.accent);
        let knob = self.px(16.0);
        let kc = Vec2::new(track.x + track.w * t, track.center().y);
        let knob_color = if hovered || active { self.theme.text } else { self.theme.accent };
        self.rect(Rect::centered(kc, knob * 0.6, knob), knob_color);

        let value_box = r.right(value_w);
        self.rect(value_box, self.theme.widget);
        let size = self.font(2.0);
        self.label(value_box, display, size, self.theme.text, Align::Center);
        changed
    }

    /// Choix parmi une liste avec des flèches < >. Renvoie `true` si le choix a changé.
    pub fn choice(&mut self, r: Rect, options: &[&str], index: &mut usize) -> bool {
        if options.is_empty() {
            return false;
        }
        *index = (*index).min(options.len() - 1);
        let arrow_w = r.h;
        let left = r.left(arrow_w);
        let right = r.right(arrow_w);
        let mid = Rect::new(r.x + arrow_w, r.y, r.w - 2.0 * arrow_w, r.h);
        self.rect(mid, self.theme.widget);
        let size = self.font(2.0);
        self.label(mid, options[*index], size, self.theme.text, Align::Center);

        let mut changed = false;
        if self.button(left, "<") {
            *index = (*index + options.len() - 1) % options.len();
            changed = true;
        }
        if self.button(right, ">") {
            *index = (*index + 1) % options.len();
            changed = true;
        }
        if !changed && self.clicked(mid) {
            *index = (*index + 1) % options.len();
            changed = true;
        }
        changed
    }
}
