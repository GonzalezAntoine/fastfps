//! Réglages du joueur, sauvegardés dans `settings.cfg` (format `clé=valeur`).

use std::fmt::Write as _;
use std::path::PathBuf;

use fastfps_engine::prelude::*;

/// Une touche du clavier ou un bouton de la souris.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    Key(KeyCode),
    Mouse(MouseButton),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Forward,
    Back,
    Left,
    Right,
    Jump,
    Sprint,
    Crouch,
    Dash,
    Flash,
    Fire,
    Restart,
}

impl Action {
    pub const ALL: [Action; 11] = [
        Action::Forward,
        Action::Back,
        Action::Left,
        Action::Right,
        Action::Jump,
        Action::Sprint,
        Action::Crouch,
        Action::Dash,
        Action::Flash,
        Action::Fire,
        Action::Restart,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::Forward => "Avancer",
            Action::Back => "Reculer",
            Action::Left => "Gauche",
            Action::Right => "Droite",
            Action::Jump => "Sauter / wall jump",
            Action::Sprint => "Sprint",
            Action::Crouch => "Accroupi / glissade",
            Action::Dash => "Dash",
            Action::Flash => "Flash",
            Action::Fire => "Tirer",
            Action::Restart => "Recommencer le defi",
        }
    }

    fn config_key(self) -> &'static str {
        match self {
            Action::Forward => "forward",
            Action::Back => "back",
            Action::Left => "left",
            Action::Right => "right",
            Action::Jump => "jump",
            Action::Sprint => "sprint",
            Action::Crouch => "crouch",
            Action::Dash => "dash",
            Action::Flash => "flash",
            Action::Fire => "fire",
            Action::Restart => "restart",
        }
    }

    /// Touches physiques : KeyW/KeyA = Z/Q sur un clavier AZERTY.
    fn default_bind(self) -> Bind {
        match self {
            Action::Forward => Bind::Key(KeyCode::KeyW),
            Action::Back => Bind::Key(KeyCode::KeyS),
            Action::Left => Bind::Key(KeyCode::KeyA),
            Action::Right => Bind::Key(KeyCode::KeyD),
            Action::Jump => Bind::Key(KeyCode::Space),
            Action::Sprint => Bind::Key(KeyCode::ShiftLeft),
            Action::Crouch => Bind::Key(KeyCode::ControlLeft),
            Action::Dash => Bind::Key(KeyCode::KeyE),
            Action::Flash => Bind::Key(KeyCode::KeyF),
            Action::Fire => Bind::Mouse(MouseButton::Left),
            Action::Restart => Bind::Key(KeyCode::KeyR),
        }
    }

    fn index(self) -> usize {
        Action::ALL.iter().position(|a| *a == self).unwrap_or(0)
    }
}

pub const CROSSHAIR_COLORS: [(&str, u32); 5] = [
    ("Blanc", 0xffffff),
    ("Vert", 0x5dff7a),
    ("Cyan", 0x5de4ff),
    ("Jaune", 0xffe45d),
    ("Rose", 0xff5dc8),
];

/// (nom, distance max de la caméra, densité du brouillard)
pub const VIEW_DISTANCES: [(&str, f32, f32); 4] = [
    ("Courte", 160.0, 0.016),
    ("Moyenne", 300.0, 0.010),
    ("Longue", 520.0, 0.007),
    ("Ultra", 900.0, 0.0045),
];

pub const DETAIL_LEVELS: [&str; 3] = ["Bas", "Moyen", "Haut"];

pub const SHADOW_LEVELS: [&str; 4] = ["Desactivees", "Basses", "Moyennes", "Hautes"];

/// Réglages graphiques groupés ; le dernier nom s'affiche quand aucun groupe ne correspond.
pub const PRESETS: [&str; 5] = ["Bas", "Moyen", "Haut", "Ultra", "Personnalise"];

/// Version du fichier de réglages (pour migrer les anciens).
const SETTINGS_VERSION: usize = 2;

/// 0 = illimité.
pub const FPS_LIMITS: [u32; 8] = [0, 30, 60, 120, 144, 165, 240, 360];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub sensitivity: f32,
    pub invert_y: bool,
    pub fov: f32,
    pub msaa: u32,
    pub vsync: bool,
    pub fps_limit: u32,
    pub fullscreen: bool,
    pub view_distance: usize,
    pub detail: usize,
    pub shadows: usize,
    /// Occlusion ambiante.
    pub ambient_occlusion: bool,
    /// Halo et rayons de lumière.
    pub bloom: bool,
    /// Taille de l'image 3D par rapport à l'écran.
    pub render_scale: f32,
    pub show_fps: bool,
    pub show_speed: bool,
    pub show_weapon: bool,
    pub head_bob: bool,
    pub dynamic_fov: bool,
    pub camera_tilt: bool,
    pub crosshair_size: f32,
    pub crosshair_color: usize,
    /// Astuces affichées pendant le défi.
    pub show_hints: bool,
    /// Rejouer la meilleure course à côté du joueur.
    pub show_ghost: bool,
    // Son (0..1)
    pub vol_master: f32,
    pub vol_effects: f32,
    pub vol_ambience: f32,
    pub vol_ui: f32,
    /// Couper le son quand la fenêtre n'a pas le focus.
    pub mute_unfocused: bool,
    pub binds: [Bind; 11],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sensitivity: 0.8,
            invert_y: false,
            fov: 90.0,
            msaa: 4,
            vsync: true,
            fps_limit: 0,
            fullscreen: true,
            view_distance: 2,
            detail: 2,
            shadows: 2,
            ambient_occlusion: true,
            bloom: true,
            render_scale: 1.0,
            show_fps: true,
            show_speed: true,
            show_weapon: true,
            head_bob: true,
            dynamic_fov: true,
            camera_tilt: true,
            crosshair_size: 1.0,
            crosshair_color: 0,
            show_hints: true,
            show_ghost: true,
            vol_master: 0.8,
            vol_effects: 1.0,
            vol_ambience: 0.6,
            vol_ui: 0.7,
            mute_unfocused: true,
            binds: Action::ALL.map(Action::default_bind),
        }
    }
}

impl Settings {
    /// `%APPDATA%\FastFPS\settings.cfg` (Windows) ou
    /// `~/Library/Application Support/FastFPS/settings.cfg` (macOS).
    fn path() -> PathBuf {
        crate::data_dir().join("settings.cfg")
    }

    pub fn bind(&self, action: Action) -> Bind {
        self.binds[action.index()]
    }

    pub fn set_bind(&mut self, action: Action, bind: Bind) {
        // Une touche ne peut servir qu'à une action : on échange avec l'ancienne.
        let old = self.bind(action);
        for b in &mut self.binds {
            if *b == bind {
                *b = old;
            }
        }
        self.binds[action.index()] = bind;
    }

    pub fn reset_binds(&mut self) {
        self.binds = Action::ALL.map(Action::default_bind);
    }

    /// Radians de rotation par unité de mouvement de souris.
    pub fn radians_per_count(&self) -> f32 {
        self.sensitivity * 0.001
    }

    pub fn down(&self, input: &Input, action: Action) -> bool {
        match self.bind(action) {
            Bind::Key(k) => input.key_down(k),
            Bind::Mouse(b) => input.mouse_down(b),
        }
    }

    pub fn pressed(&self, input: &Input, action: Action) -> bool {
        match self.bind(action) {
            Bind::Key(k) => input.key_pressed(k),
            Bind::Mouse(b) => input.mouse_pressed(b),
        }
    }

    pub fn load() -> Self {
        let mut s = Settings::default();
        let mut version = 1;
        // Ancien emplacement (dossier courant) repris si le nouveau n'existe pas encore.
        let text = std::fs::read_to_string(Self::path()).or_else(|_| std::fs::read_to_string("settings.cfg"));
        let Ok(text) = text else { return s };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            match (key.trim(), value.trim()) {
                ("version", v) => version = v.parse().unwrap_or(1),
                (key, value) => s.set(key, value),
            }
        }
        // Les réglages des versions précédentes enregistraient le mode fenêtré par défaut :
        // on passe une fois en plein écran (le joueur peut toujours revenir en fenêtré).
        if version < SETTINGS_VERSION {
            s.fullscreen = true;
        }
        s
    }

    /// Change un réglage d'après son nom dans le fichier (une valeur invalide est ignorée).
    pub fn set(&mut self, key: &str, value: &str) {
        let f = || value.parse::<f32>().ok();
        let u = || value.parse::<usize>().ok();
        let b = || value.parse::<bool>().ok();
        match key {
            "sensitivity" => self.sensitivity = f().unwrap_or(self.sensitivity).clamp(0.05, 10.0),
            "invert_y" => self.invert_y = b().unwrap_or(self.invert_y),
            "fov" => self.fov = f().unwrap_or(self.fov).clamp(60.0, 120.0),
            "msaa" => self.msaa = u().map_or(self.msaa, |v| v as u32),
            "vsync" => self.vsync = b().unwrap_or(self.vsync),
            "fps_limit" => self.fps_limit = u().map_or(self.fps_limit, |v| v as u32),
            "fullscreen" => self.fullscreen = b().unwrap_or(self.fullscreen),
            "view_distance" => self.view_distance = u().unwrap_or(self.view_distance).min(VIEW_DISTANCES.len() - 1),
            "detail" => self.detail = u().unwrap_or(self.detail).min(DETAIL_LEVELS.len() - 1),
            "shadows" => self.shadows = u().unwrap_or(self.shadows).min(SHADOW_LEVELS.len() - 1),
            "ambient_occlusion" => self.ambient_occlusion = b().unwrap_or(self.ambient_occlusion),
            "bloom" => self.bloom = b().unwrap_or(self.bloom),
            "render_scale" => self.render_scale = f().unwrap_or(self.render_scale).clamp(0.5, 1.0),
            "show_fps" => self.show_fps = b().unwrap_or(self.show_fps),
            "show_speed" => self.show_speed = b().unwrap_or(self.show_speed),
            "show_weapon" => self.show_weapon = b().unwrap_or(self.show_weapon),
            "head_bob" => self.head_bob = b().unwrap_or(self.head_bob),
            "dynamic_fov" => self.dynamic_fov = b().unwrap_or(self.dynamic_fov),
            "camera_tilt" => self.camera_tilt = b().unwrap_or(self.camera_tilt),
            "show_hints" => self.show_hints = b().unwrap_or(self.show_hints),
            "show_ghost" => self.show_ghost = b().unwrap_or(self.show_ghost),
            "vol_master" => self.vol_master = f().unwrap_or(self.vol_master).clamp(0.0, 1.0),
            "vol_effects" => self.vol_effects = f().unwrap_or(self.vol_effects).clamp(0.0, 1.0),
            "vol_ambience" => self.vol_ambience = f().unwrap_or(self.vol_ambience).clamp(0.0, 1.0),
            "vol_ui" => self.vol_ui = f().unwrap_or(self.vol_ui).clamp(0.0, 1.0),
            "mute_unfocused" => self.mute_unfocused = b().unwrap_or(self.mute_unfocused),
            "crosshair_size" => self.crosshair_size = f().unwrap_or(self.crosshair_size).clamp(0.5, 3.0),
            "crosshair_color" => self.crosshair_color = u().unwrap_or(0).min(CROSSHAIR_COLORS.len() - 1),
            k if k.starts_with("bind.") => {
                let name = &k[5..];
                if let (Some(a), Some(bind)) =
                    (Action::ALL.iter().find(|a| a.config_key() == name), parse_bind(value))
                {
                    self.binds[a.index()] = bind;
                }
            }
            _ => {}
        }
    }

    /// Qualité du rendu demandée au moteur.
    pub fn quality(&self) -> Quality {
        Quality {
            shadows: self.shadows as u32,
            ambient_occlusion: self.ambient_occlusion,
            bloom: self.bloom,
            god_rays: self.bloom,
            textures: true,
            render_scale: self.render_scale,
        }
    }

    /// (msaa, distance, détails, ombres, occlusion, halo, échelle) de chaque groupe de `PRESETS`.
    const PRESET_VALUES: [(u32, usize, usize, usize, bool, bool, f32); 4] = [
        (1, 1, 0, 0, false, false, 0.75),
        (2, 1, 1, 1, false, true, 1.0),
        (4, 2, 2, 2, true, true, 1.0),
        (8, 3, 2, 3, true, true, 1.0),
    ];

    pub fn preset(&self) -> usize {
        let now = (
            self.msaa,
            self.view_distance,
            self.detail,
            self.shadows,
            self.ambient_occlusion,
            self.bloom,
            self.render_scale,
        );
        Self::PRESET_VALUES.iter().position(|p| *p == now).unwrap_or(PRESETS.len() - 1)
    }

    pub fn apply_preset(&mut self, index: usize) {
        if let Some(p) = Self::PRESET_VALUES.get(index) {
            (
                self.msaa,
                self.view_distance,
                self.detail,
                self.shadows,
                self.ambient_occlusion,
                self.bloom,
                self.render_scale,
            ) = *p;
        }
    }

    pub fn save(&self) {
        let mut out = String::from("# Réglages FastFPS (modifiables aussi dans le jeu)\n");
        let _ = writeln!(out, "version={SETTINGS_VERSION}");
        let _ = writeln!(out, "sensitivity={}", self.sensitivity);
        let _ = writeln!(out, "invert_y={}", self.invert_y);
        let _ = writeln!(out, "fov={}", self.fov);
        let _ = writeln!(out, "msaa={}", self.msaa);
        let _ = writeln!(out, "vsync={}", self.vsync);
        let _ = writeln!(out, "fps_limit={}", self.fps_limit);
        let _ = writeln!(out, "fullscreen={}", self.fullscreen);
        let _ = writeln!(out, "view_distance={}", self.view_distance);
        let _ = writeln!(out, "detail={}", self.detail);
        let _ = writeln!(out, "shadows={}", self.shadows);
        let _ = writeln!(out, "ambient_occlusion={}", self.ambient_occlusion);
        let _ = writeln!(out, "bloom={}", self.bloom);
        let _ = writeln!(out, "render_scale={}", self.render_scale);
        let _ = writeln!(out, "show_fps={}", self.show_fps);
        let _ = writeln!(out, "show_speed={}", self.show_speed);
        let _ = writeln!(out, "show_weapon={}", self.show_weapon);
        let _ = writeln!(out, "head_bob={}", self.head_bob);
        let _ = writeln!(out, "dynamic_fov={}", self.dynamic_fov);
        let _ = writeln!(out, "camera_tilt={}", self.camera_tilt);
        let _ = writeln!(out, "show_hints={}", self.show_hints);
        let _ = writeln!(out, "show_ghost={}", self.show_ghost);
        let _ = writeln!(out, "vol_master={}", self.vol_master);
        let _ = writeln!(out, "vol_effects={}", self.vol_effects);
        let _ = writeln!(out, "vol_ambience={}", self.vol_ambience);
        let _ = writeln!(out, "vol_ui={}", self.vol_ui);
        let _ = writeln!(out, "mute_unfocused={}", self.mute_unfocused);
        let _ = writeln!(out, "crosshair_size={}", self.crosshair_size);
        let _ = writeln!(out, "crosshair_color={}", self.crosshair_color);
        for a in Action::ALL {
            let _ = writeln!(out, "bind.{}={}", a.config_key(), bind_to_string(self.bind(a)));
        }
        if let Err(e) = std::fs::write(Self::path(), out) {
            log::warn!("Impossible d'enregistrer les réglages : {e}");
        }
    }
}

// ---- Noms des touches ------------------------------------------------------------

const KEYS: &[(KeyCode, &str)] = &[
    (KeyCode::KeyA, "A"), (KeyCode::KeyB, "B"), (KeyCode::KeyC, "C"), (KeyCode::KeyD, "D"),
    (KeyCode::KeyE, "E"), (KeyCode::KeyF, "F"), (KeyCode::KeyG, "G"), (KeyCode::KeyH, "H"),
    (KeyCode::KeyI, "I"), (KeyCode::KeyJ, "J"), (KeyCode::KeyK, "K"), (KeyCode::KeyL, "L"),
    (KeyCode::KeyM, "M"), (KeyCode::KeyN, "N"), (KeyCode::KeyO, "O"), (KeyCode::KeyP, "P"),
    (KeyCode::KeyQ, "Q"), (KeyCode::KeyR, "R"), (KeyCode::KeyS, "S"), (KeyCode::KeyT, "T"),
    (KeyCode::KeyU, "U"), (KeyCode::KeyV, "V"), (KeyCode::KeyW, "W"), (KeyCode::KeyX, "X"),
    (KeyCode::KeyY, "Y"), (KeyCode::KeyZ, "Z"),
    (KeyCode::Digit0, "0"), (KeyCode::Digit1, "1"), (KeyCode::Digit2, "2"), (KeyCode::Digit3, "3"),
    (KeyCode::Digit4, "4"), (KeyCode::Digit5, "5"), (KeyCode::Digit6, "6"), (KeyCode::Digit7, "7"),
    (KeyCode::Digit8, "8"), (KeyCode::Digit9, "9"),
    (KeyCode::F1, "F1"), (KeyCode::F2, "F2"), (KeyCode::F4, "F4"), (KeyCode::F5, "F5"),
    (KeyCode::F6, "F6"), (KeyCode::F7, "F7"), (KeyCode::F8, "F8"), (KeyCode::F9, "F9"),
    (KeyCode::F10, "F10"),
    (KeyCode::Space, "Espace"), (KeyCode::Tab, "Tab"), (KeyCode::CapsLock, "Verr Maj"),
    (KeyCode::ShiftLeft, "Maj G"), (KeyCode::ShiftRight, "Maj D"),
    (KeyCode::ControlLeft, "Ctrl G"), (KeyCode::ControlRight, "Ctrl D"),
    (KeyCode::AltLeft, "Alt"), (KeyCode::AltRight, "Alt Gr"),
    (KeyCode::Enter, "Entree"), (KeyCode::Backspace, "Retour"),
    (KeyCode::ArrowUp, "Haut"), (KeyCode::ArrowDown, "Bas"),
    (KeyCode::ArrowLeft, "Fleche G"), (KeyCode::ArrowRight, "Fleche D"),
    (KeyCode::Backquote, "²"), (KeyCode::Minus, "-"), (KeyCode::Equal, "="),
    (KeyCode::BracketLeft, "["), (KeyCode::BracketRight, "]"), (KeyCode::Semicolon, ";"),
    (KeyCode::Quote, "'"), (KeyCode::Comma, ","), (KeyCode::Period, "."), (KeyCode::Slash, "/"),
    (KeyCode::Backslash, "\\"), (KeyCode::IntlBackslash, "<"),
    (KeyCode::Insert, "Inser"), (KeyCode::Delete, "Suppr"), (KeyCode::Home, "Debut"),
    (KeyCode::End, "Fin"), (KeyCode::PageUp, "Page Haut"), (KeyCode::PageDown, "Page Bas"),
    (KeyCode::Numpad0, "Pav 0"), (KeyCode::Numpad1, "Pav 1"), (KeyCode::Numpad2, "Pav 2"),
    (KeyCode::Numpad3, "Pav 3"), (KeyCode::Numpad4, "Pav 4"), (KeyCode::Numpad5, "Pav 5"),
    (KeyCode::Numpad6, "Pav 6"), (KeyCode::Numpad7, "Pav 7"), (KeyCode::Numpad8, "Pav 8"),
    (KeyCode::Numpad9, "Pav 9"),
];

const BUTTONS: &[(MouseButton, &str, &str)] = &[
    (MouseButton::Left, "Left", "Clic G"),
    (MouseButton::Right, "Right", "Clic D"),
    (MouseButton::Middle, "Middle", "Clic molette"),
    (MouseButton::Back, "Back", "Souris 4"),
    (MouseButton::Forward, "Forward", "Souris 5"),
];

/// Touches qu'on peut assigner (Échap, F3, F11 et F12 sont réservées).
pub fn is_bindable(key: KeyCode) -> bool {
    KEYS.iter().any(|(k, _)| *k == key)
}

pub fn is_bindable_button(button: MouseButton) -> bool {
    BUTTONS.iter().any(|(b, _, _)| *b == button)
}

/// Nom affiché : on privilégie le caractère réel de la touche (AZERTY, QWERTZ…).
pub fn bind_label(input: &Input, bind: Bind) -> String {
    match bind {
        Bind::Key(k) => {
            let fixed = KEYS.iter().find(|(key, _)| *key == k).map(|(_, n)| *n).unwrap_or("?");
            let is_char = fixed.chars().count() == 1;
            match input.key_label(k) {
                Some(l) if is_char => l.to_string(),
                _ => fixed.to_string(),
            }
        }
        Bind::Mouse(b) => BUTTONS.iter().find(|(x, _, _)| *x == b).map_or("?", |(_, _, n)| n).to_string(),
    }
}

fn bind_to_string(bind: Bind) -> String {
    match bind {
        Bind::Key(k) => format!("Key:{k:?}"),
        Bind::Mouse(b) => format!("Mouse:{}", BUTTONS.iter().find(|(x, _, _)| *x == b).map_or("Left", |(_, n, _)| n)),
    }
}

fn parse_bind(s: &str) -> Option<Bind> {
    if let Some(name) = s.strip_prefix("Key:") {
        KEYS.iter().find(|(k, _)| format!("{k:?}") == name).map(|(k, _)| Bind::Key(*k))
    } else if let Some(name) = s.strip_prefix("Mouse:") {
        BUTTONS.iter().find(|(_, n, _)| *n == name).map(|(b, _, _)| Bind::Mouse(*b))
    } else {
        None
    }
}
