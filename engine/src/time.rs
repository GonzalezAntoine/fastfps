use std::time::Instant;

/// Informations de temps, disponibles via `ctx.time()`.
#[derive(Debug)]
pub struct Time {
    start: Instant,
    last: Instant,
    delta: f32,
    elapsed: f64,
    fixed_delta: f32,
    alpha: f32,
    frame: u64,
    fps: f32,
    fps_timer: f32,
    fps_frames: u32,
}

impl Time {
    pub(crate) fn new(fixed_hz: f32) -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            delta: 0.0,
            elapsed: 0.0,
            fixed_delta: 1.0 / fixed_hz.max(1.0),
            alpha: 0.0,
            frame: 0,
            fps: 0.0,
            fps_timer: 0.0,
            fps_frames: 0,
        }
    }

    pub(crate) fn begin_frame(&mut self) -> f32 {
        let now = Instant::now();
        // On borne le delta : après un freeze (déplacement de fenêtre, breakpoint…)
        // on ne veut pas simuler 3 secondes d'un coup.
        let dt = (now - self.last).as_secs_f32().min(0.25);
        self.last = now;
        self.delta = dt;
        self.elapsed = (now - self.start).as_secs_f64();
        self.frame += 1;

        self.fps_timer += dt;
        self.fps_frames += 1;
        if self.fps_timer >= 0.5 {
            self.fps = self.fps_frames as f32 / self.fps_timer;
            self.fps_timer = 0.0;
            self.fps_frames = 0;
        }
        dt
    }

    pub(crate) fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(0.0, 1.0);
    }

    /// Durée de la dernière image (secondes). À utiliser dans `update` / `render`.
    pub fn delta(&self) -> f32 {
        self.delta
    }

    /// Pas de temps fixe de la simulation (secondes). À utiliser dans `fixed_update`.
    pub fn fixed_delta(&self) -> f32 {
        self.fixed_delta
    }

    /// Temps écoulé depuis le lancement (secondes).
    pub fn elapsed(&self) -> f32 {
        self.elapsed as f32
    }

    pub fn elapsed_f64(&self) -> f64 {
        self.elapsed
    }

    /// Facteur d'interpolation (0..1) entre les deux derniers pas fixes.
    /// Sert à lisser l'affichage d'objets simulés en `fixed_update`.
    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    pub fn fps(&self) -> f32 {
        self.fps
    }
}
