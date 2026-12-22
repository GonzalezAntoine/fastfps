//! Boucle de jeu : fenêtre, évènements, pas de temps fixe, rendu.
//!
//! Chaque image :
//! 1. `Game::update`        — une fois par image (souris, tir, animations visuelles) ;
//! 2. `Game::fixed_update`  — 0..N fois, à fréquence fixe (déplacements, physique) ;
//! 3. `Game::render`        — remplit la [`Frame`] (caméra, meshes, lignes, UI).

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::audio::Audio;
use crate::input::Input;
use crate::mesh::MeshData;
use crate::render::{Frame, MeshId, Quality, RenderStats, Renderer, StaticProp};
use crate::time::Time;

/// Nombre max de pas fixes par image (évite la « spirale de la mort » si le jeu rame).
const MAX_FIXED_STEPS: u32 = 8;

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub vsync: bool,
    /// Anti-aliasing : 1 (désactivé) ou 4. Retombe à 1 si non supporté.
    pub msaa_samples: u32,
    /// Fréquence de `fixed_update` (Hz).
    pub fixed_hz: f32,
    /// Affiche les FPS et le statut du jeu dans le titre de la fenêtre.
    pub show_stats_in_title: bool,
    /// Touche de capture d'écran (enregistre un .bmp dans le dossier courant).
    pub screenshot_key: Option<KeyCode>,
    /// Dossier des captures d'écran (dossier courant si `None`).
    pub screenshot_dir: Option<std::path::PathBuf>,
    /// Ouvre la fenêtre directement en plein écran (sans bordure).
    pub fullscreen: bool,
    /// Écran où ouvrir la fenêtre : 1 = principal, 2 = le suivant… (`None` : choix du système).
    pub monitor: Option<usize>,
    /// La fenêtre prend le focus à l'ouverture.
    pub focused: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            title: "fastfps".into(),
            width: 1280,
            height: 720,
            vsync: true,
            msaa_samples: 4,
            fixed_hz: 60.0,
            show_stats_in_title: true,
            screenshot_key: Some(KeyCode::F12),
            screenshot_dir: None,
            fullscreen: false,
            monitor: None,
            focused: true,
        }
    }
}

/// À implémenter par votre jeu.
pub trait Game: Sized + 'static {
    /// Création du jeu : charger les meshes, construire le niveau…
    fn init(ctx: &mut Context) -> Self;

    /// Appelé une fois par image. `ctx.time().delta()` = durée de l'image.
    fn update(&mut self, _ctx: &mut Context) {}

    /// Appelé à fréquence fixe. `ctx.time().fixed_delta()` = durée du pas.
    fn fixed_update(&mut self, _ctx: &mut Context) {}

    /// Remplit la frame à afficher.
    fn render(&mut self, _ctx: &mut Context, _frame: &mut Frame) {}
}

/// Accès au moteur depuis le jeu.
pub struct Context<'a> {
    window: &'a Window,
    renderer: &'a mut Renderer,
    input: &'a mut Input,
    time: &'a Time,
    status: &'a mut String,
    exit: &'a mut bool,
    fps_limit: &'a mut Option<f32>,
    audio: &'a mut Audio,
}

impl Context<'_> {
    pub fn input(&self) -> &Input {
        self.input
    }

    /// Sortie son (silencieuse s'il n'y a pas de périphérique audio).
    pub fn audio(&mut self) -> &mut Audio {
        self.audio
    }

    pub fn time(&self) -> &Time {
        self.time
    }

    /// Envoie un mesh au GPU.
    pub fn create_mesh(&mut self, mesh: &MeshData) -> MeshId {
        self.renderer.create_mesh(mesh)
    }

    /// Remplace le contenu d'un mesh existant.
    pub fn update_mesh(&mut self, id: MeshId, mesh: &MeshData) {
        self.renderer.update_mesh(id, mesh);
    }

    /// Remplace le décor fixe. Il reste sur place d'une image à l'autre : bien moins coûteux
    /// que de redessiner chaque objet. L'afficher avec `Frame::draw_static_scene`.
    pub fn set_static_scene(&mut self, props: impl IntoIterator<Item = StaticProp>) {
        self.renderer.set_static_scene(props);
    }

    /// Règle les effets graphiques.
    pub fn set_quality(&mut self, quality: Quality) {
        self.renderer.set_quality(quality);
    }

    /// Capture (cache et bloque) la souris pour la vue FPS.
    pub fn set_cursor_grab(&mut self, grab: bool) {
        set_cursor_grab(self.window, self.input, grab);
    }

    pub fn cursor_grabbed(&self) -> bool {
        self.input.cursor_grabbed
    }

    pub fn toggle_fullscreen(&mut self) {
        let fs = self.is_fullscreen();
        self.set_fullscreen(!fs);
    }

    pub fn is_fullscreen(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    /// Plein écran « fenêtré sans bordure » sur l'écran courant.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        if fullscreen != self.is_fullscreen() {
            self.window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
        }
    }

    pub fn vsync(&self) -> bool {
        self.renderer.vsync()
    }

    pub fn set_vsync(&mut self, vsync: bool) {
        self.renderer.set_vsync(vsync);
    }

    /// Niveaux d'anti-aliasing supportés par le GPU (ex. `[1, 2, 4, 8]`).
    pub fn supported_msaa(&self) -> Vec<u32> {
        self.renderer.supported_msaa().to_vec()
    }

    pub fn msaa(&self) -> u32 {
        self.renderer.msaa()
    }

    /// Change l'anti-aliasing. Renvoie la valeur réellement appliquée.
    pub fn set_msaa(&mut self, samples: u32) -> u32 {
        self.renderer.set_msaa(samples)
    }

    /// Limite d'images par seconde (`None` = illimité).
    pub fn set_fps_limit(&mut self, limit: Option<f32>) {
        *self.fps_limit = limit.filter(|l| *l > 0.0);
    }

    /// Statistiques de rendu de l'image précédente.
    pub fn render_stats(&self) -> RenderStats {
        self.renderer.stats()
    }

    /// Taille de la zone de rendu en pixels.
    pub fn window_size(&self) -> Vec2 {
        let (w, h) = self.renderer.size();
        Vec2::new(w as f32, h as f32)
    }

    /// Texte affiché dans le titre de la fenêtre (score, état…).
    pub fn set_status(&mut self, status: impl Into<String>) {
        *self.status = status.into();
    }

    /// Enregistre une capture d'écran (.bmp) à la fin de l'image en cours.
    pub fn screenshot(&mut self, path: impl Into<std::path::PathBuf>) {
        self.renderer.request_screenshot(path);
    }

    pub fn quit(&mut self) {
        *self.exit = true;
    }
}

fn set_cursor_grab(window: &Window, input: &mut Input, grab: bool) {
    if grab {
        // `Locked` n'existe pas partout (ex. Windows) : on retombe sur `Confined`.
        // Les mouvements bruts de la souris continuent d'arriver dans les deux cas.
        let _ = window
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
        window.set_cursor_visible(false);
        input.cursor_grabbed = true;
    } else {
        let _ = window.set_cursor_grab(CursorGrabMode::None);
        window.set_cursor_visible(true);
        input.cursor_grabbed = false;
    }
}

/// Lance le jeu. Ne rend la main qu'à la fermeture de la fenêtre.
pub fn run<G: Game>(config: EngineConfig) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::<G> { config, state: None, error: None };
    event_loop.run_app(&mut app)?;
    match app.error {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}

struct App<G: Game> {
    config: EngineConfig,
    state: Option<State<G>>,
    error: Option<String>,
}

struct State<G: Game> {
    window: Arc<Window>,
    renderer: Renderer,
    input: Input,
    time: Time,
    frame: Frame,
    game: G,
    status: String,
    exit: bool,
    fps_limit: Option<f32>,
    frame_deadline: Option<Instant>,
    audio: Audio,
    accumulator: f32,
    title_timer: f32,
    screenshot_count: u32,
}

/// Construit un `Context` à partir des champs (emprunts disjoints de `State`).
macro_rules! context {
    ($s:expr) => {
        Context {
            window: &$s.window,
            renderer: &mut $s.renderer,
            input: &mut $s.input,
            time: &$s.time,
            status: &mut $s.status,
            exit: &mut $s.exit,
            fps_limit: &mut $s.fps_limit,
            audio: &mut $s.audio,
        }
    };
}

impl<G: Game> State<G> {
    fn tick(&mut self, config: &EngineConfig) {
        let dt = self.time.begin_frame();
        let tick_start = Instant::now();
        self.renderer.wait = Duration::ZERO;
        let (w, h) = self.renderer.size();
        self.frame.begin(Vec2::new(w as f32, h as f32), self.time.elapsed());

        if let Some(key) = config.screenshot_key {
            if self.input.key_pressed(key) {
                self.screenshot_count += 1;
                // Horodatage pour ne jamais écraser une ancienne capture.
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let name = format!("capture_{stamp}_{}.bmp", self.screenshot_count);
                let path = match &config.screenshot_dir {
                    Some(dir) => {
                        let _ = std::fs::create_dir_all(dir);
                        dir.join(name)
                    }
                    None => name.into(),
                };
                self.renderer.request_screenshot(path);
            }
        }

        self.game.update(&mut context!(self));

        let fixed = self.time.fixed_delta();
        self.accumulator += dt;
        let mut steps = 0;
        while self.accumulator >= fixed {
            self.game.fixed_update(&mut context!(self));
            self.accumulator -= fixed;
            steps += 1;
            if steps >= MAX_FIXED_STEPS {
                self.accumulator = 0.0;
                break;
            }
        }
        self.time.set_alpha(self.accumulator / fixed);

        self.game.render(&mut context!(self), &mut self.frame);
        self.renderer.render(&mut self.frame);
        let busy = tick_start.elapsed().saturating_sub(self.renderer.wait);
        self.renderer.cpu_ms = busy.as_secs_f32() * 1000.0;
        self.input.end_frame();

        if config.show_stats_in_title {
            self.title_timer -= dt;
            if self.title_timer <= 0.0 {
                self.title_timer = 0.25;
                let mut title = format!("{} | {:.0} FPS", config.title, self.time.fps());
                if !self.status.is_empty() {
                    title.push_str(" | ");
                    title.push_str(&self.status);
                }
                self.window.set_title(&title);
            }
        }

        // Limiteur d'images : on dort l'essentiel du temps restant puis on attend
        // activement la dernière milliseconde (le sommeil Windows est imprécis).
        // L'échéance avance d'une période à chaque image, ce qui compense aussi le
        // temps passé hors de tick() (évènements, présentation).
        match self.fps_limit {
            Some(limit) => {
                let period = Duration::from_secs_f32(1.0 / limit);
                let now = Instant::now();
                let mut deadline = self.frame_deadline.map_or(now + period, |d| d + period);
                if deadline + period < now {
                    deadline = now; // trop en retard : on repart de maintenant
                }
                self.frame_deadline = Some(deadline);
                if deadline > now {
                    let remaining = deadline - now;
                    if remaining > Duration::from_millis(2) {
                        std::thread::sleep(remaining - Duration::from_millis(2));
                    }
                    while Instant::now() < deadline {
                        std::hint::spin_loop();
                    }
                }
            }
            None => self.frame_deadline = None,
        }
    }
}

impl<G: Game> ApplicationHandler for App<G> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        // L'écran principal d'abord, puis les autres. Un numéro inconnu est ignoré.
        let monitor = self.config.monitor.and_then(|n| {
            let primary = event_loop.primary_monitor();
            let others = event_loop.available_monitors().filter(|m| Some(m) != primary.as_ref());
            let found = primary.clone().into_iter().chain(others).nth(n.checked_sub(1)?);
            if found.is_none() {
                log::warn!("Écran {n} introuvable");
            }
            found
        });
        let mut attrs = Window::default_attributes()
            .with_active(self.config.focused)
            .with_title(&self.config.title)
            .with_inner_size(LogicalSize::new(self.config.width, self.config.height))
            .with_fullscreen(self.config.fullscreen.then(|| Fullscreen::Borderless(monitor.clone())));
        if let Some(m) = &monitor {
            let p = m.position();
            attrs = attrs.with_position(PhysicalPosition::new(p.x + 80, p.y + 80));
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.error = Some(format!("Création de la fenêtre impossible : {e}"));
                event_loop.exit();
                return;
            }
        };
        let mut renderer = match pollster::block_on(Renderer::new(window.clone(), &self.config)) {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(format!("Initialisation GPU impossible : {e}"));
                event_loop.exit();
                return;
            }
        };

        let mut input = Input::new();
        let time = Time::new(self.config.fixed_hz);
        let mut status = String::new();
        let mut exit = false;
        let mut fps_limit = None;
        let mut audio = Audio::new();
        let game = G::init(&mut Context {
            window: &window,
            renderer: &mut renderer,
            input: &mut input,
            time: &time,
            status: &mut status,
            exit: &mut exit,
            fps_limit: &mut fps_limit,
            audio: &mut audio,
        });

        self.state = Some(State {
            window,
            renderer,
            input,
            time,
            frame: Frame::new(),
            game,
            status,
            exit,
            fps_limit,
            frame_deadline: None,
            audio,
            accumulator: 0.0,
            title_timer: 0.0,
            screenshot_count: 0,
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => state.renderer.resize(size.width, size.height),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if let Key::Character(text) = &event.logical_key {
                        state.input.learn_key_label(code, text);
                    }
                    state.input.on_key(code, event.state.is_pressed(), event.repeat);
                }
            }
            WindowEvent::MouseInput { state: button_state, button, .. } => {
                state.input.on_mouse_button(button, button_state.is_pressed());
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                state.input.on_scroll(lines);
            }
            WindowEvent::CursorMoved { position, .. } => {
                state.input.on_cursor_moved(position.x as f32, position.y as f32);
            }
            WindowEvent::Focused(focused) => {
                state.input.focused = focused;
                if !focused {
                    state.input.release_all();
                    set_cursor_grab(&state.window, &mut state.input, false);
                }
            }
            WindowEvent::RedrawRequested => {
                state.tick(&self.config);
                if state.exit {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let (Some(state), DeviceEvent::MouseMotion { delta }) = (self.state.as_mut(), event) {
            state.input.on_mouse_motion(delta.0 as f32, delta.1 as f32);
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }
}
