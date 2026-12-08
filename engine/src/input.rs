//! État du clavier et de la souris.
//!
//! Les touches sont des touches **physiques** (`KeyCode`) : `KeyCode::KeyW` correspond
//! à la touche située à l'emplacement du W sur un clavier QWERTY, donc au **Z sur AZERTY**.
//! Un jeu qui utilise W/A/S/D fonctionne ainsi directement en Z/Q/S/D.

use std::collections::{HashMap, HashSet};

use glam::Vec2;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

#[derive(Default, Debug)]
pub struct Input {
    keys_down: HashSet<KeyCode>,
    keys_pressed: HashSet<KeyCode>,
    keys_released: HashSet<KeyCode>,
    buttons_down: HashSet<MouseButton>,
    buttons_pressed: HashSet<MouseButton>,
    buttons_released: HashSet<MouseButton>,
    mouse_delta: Vec2,
    scroll: f32,
    cursor_position: Vec2,
    key_labels: HashMap<KeyCode, String>,
    pub(crate) cursor_grabbed: bool,
    pub(crate) focused: bool,
}

/// Disposition AZERTY active ? (Windows : on lit la langue du clavier.)
#[cfg(windows)]
fn is_azerty() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetKeyboardLayout(thread_id: u32) -> isize;
    }
    // SAFETY : fonction Win32 sans effet de bord ; 0 = thread courant.
    let lang = unsafe { GetKeyboardLayout(0) } as u32 & 0xffff;
    // Français (France), français (Belgique), français (Monaco)
    matches!(lang, 0x040c | 0x080c | 0x180c)
}

#[cfg(not(windows))]
fn is_azerty() -> bool {
    false
}

impl Input {
    /// Crée l'état d'entrée en pré-remplissant les noms de touches de la disposition AZERTY.
    pub(crate) fn new() -> Self {
        let mut input = Self { focused: true, ..Self::default() };
        if is_azerty() {
            let azerty = [
                (KeyCode::KeyQ, "A"),
                (KeyCode::KeyW, "Z"),
                (KeyCode::KeyA, "Q"),
                (KeyCode::KeyZ, "W"),
                (KeyCode::Semicolon, "M"),
                (KeyCode::KeyM, ","),
                (KeyCode::Digit1, "&"),
                (KeyCode::Digit2, "É"),
                (KeyCode::Digit3, "\""),
                (KeyCode::Digit4, "'"),
                (KeyCode::Digit5, "("),
                (KeyCode::Digit6, "-"),
                (KeyCode::Digit7, "È"),
                (KeyCode::Digit8, "_"),
                (KeyCode::Digit9, "Ç"),
                (KeyCode::Digit0, "À"),
            ];
            for (k, l) in azerty {
                input.key_labels.insert(k, l.to_string());
            }
        }
        input
    }

    // ---- API publique -------------------------------------------------------

    /// Touche maintenue.
    pub fn key_down(&self, key: KeyCode) -> bool {
        self.keys_down.contains(&key)
    }

    /// Touche enfoncée pendant cette image.
    pub fn key_pressed(&self, key: KeyCode) -> bool {
        self.keys_pressed.contains(&key)
    }

    /// Touche relâchée pendant cette image.
    pub fn key_released(&self, key: KeyCode) -> bool {
        self.keys_released.contains(&key)
    }

    pub fn mouse_down(&self, button: MouseButton) -> bool {
        self.buttons_down.contains(&button)
    }

    pub fn mouse_pressed(&self, button: MouseButton) -> bool {
        self.buttons_pressed.contains(&button)
    }

    pub fn mouse_released(&self, button: MouseButton) -> bool {
        self.buttons_released.contains(&button)
    }

    /// Déplacement brut de la souris depuis la dernière image (pixels « bruts »,
    /// non accélérés). Uniquement quand le curseur est capturé.
    pub fn mouse_delta(&self) -> Vec2 {
        self.mouse_delta
    }

    /// Molette depuis la dernière image (en « crans »).
    pub fn scroll_delta(&self) -> f32 {
        self.scroll
    }

    /// Position du curseur dans la fenêtre (pixels).
    pub fn cursor_position(&self) -> Vec2 {
        self.cursor_position
    }

    pub fn cursor_grabbed(&self) -> bool {
        self.cursor_grabbed
    }

    /// La fenêtre du jeu a-t-elle le focus ?
    pub fn window_focused(&self) -> bool {
        self.focused
    }

    /// Touches enfoncées pendant cette image (pour l'assignation des touches).
    pub fn pressed_keys(&self) -> impl Iterator<Item = KeyCode> + '_ {
        self.keys_pressed.iter().copied()
    }

    /// Boutons de souris enfoncés pendant cette image.
    pub fn pressed_buttons(&self) -> impl Iterator<Item = MouseButton> + '_ {
        self.buttons_pressed.iter().copied()
    }

    /// Caractère réellement imprimé sur la touche selon la disposition du clavier
    /// (ex. « Z » pour `KeyW` en AZERTY). Connu dès que la touche a été pressée une fois.
    pub fn key_label(&self, key: KeyCode) -> Option<&str> {
        self.key_labels.get(&key).map(String::as_str)
    }

    /// -1, 0 ou 1 selon les deux touches. Pratique pour les déplacements.
    pub fn axis(&self, negative: KeyCode, positive: KeyCode) -> f32 {
        let mut v = 0.0;
        if self.key_down(negative) {
            v -= 1.0;
        }
        if self.key_down(positive) {
            v += 1.0;
        }
        v
    }

    // ---- Alimenté par la boucle d'évènements -------------------------------

    pub(crate) fn on_key(&mut self, key: KeyCode, pressed: bool, repeat: bool) {
        if pressed {
            if self.keys_down.insert(key) && !repeat {
                self.keys_pressed.insert(key);
            }
        } else if self.keys_down.remove(&key) {
            self.keys_released.insert(key);
        }
    }

    pub(crate) fn learn_key_label(&mut self, key: KeyCode, text: &str) {
        let label = text.to_uppercase();
        if !label.trim().is_empty() && label.chars().count() <= 2 {
            self.key_labels.insert(key, label);
        }
    }

    pub(crate) fn on_mouse_button(&mut self, button: MouseButton, pressed: bool) {
        if pressed {
            if self.buttons_down.insert(button) {
                self.buttons_pressed.insert(button);
            }
        } else if self.buttons_down.remove(&button) {
            self.buttons_released.insert(button);
        }
    }

    pub(crate) fn on_mouse_motion(&mut self, dx: f32, dy: f32) {
        if self.cursor_grabbed {
            self.mouse_delta += Vec2::new(dx, dy);
        }
    }

    pub(crate) fn on_scroll(&mut self, lines: f32) {
        self.scroll += lines;
    }

    pub(crate) fn on_cursor_moved(&mut self, x: f32, y: f32) {
        self.cursor_position = Vec2::new(x, y);
    }

    /// Perte de focus : on relâche tout pour éviter les touches « collées ».
    pub(crate) fn release_all(&mut self) {
        self.keys_released.extend(self.keys_down.drain());
        self.buttons_released.extend(self.buttons_down.drain());
    }

    pub(crate) fn end_frame(&mut self) {
        self.keys_pressed.clear();
        self.keys_released.clear();
        self.buttons_pressed.clear();
        self.buttons_released.clear();
        self.mouse_delta = Vec2::ZERO;
        self.scroll = 0.0;
    }
}
