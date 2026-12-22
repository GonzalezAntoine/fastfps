//! Démo FPS low-poly orientée mouvement : arène, zone de parkour, cibles, menus.
//!
//! Commandes par défaut (modifiables dans Paramètres > Touches) :
//! ZQSD bouger, Espace sauter (double saut, wall jump), Maj sprint, Ctrl glissade,
//! E dash, F flash, clic gauche tirer, Échap menu, F3 debug, F11 plein écran, F12 capture.

// En release sous Windows : pas de fenêtre de console à côté du jeu.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod campaign;
mod challenge;
mod custom;
mod editor;
mod horde;
mod level;
mod menu;
mod models;
mod settings;
mod sfx;
mod speedrun;
mod traps;

use std::f32::consts::TAU;

use fastfps_engine::noise::Rng;
use fastfps_engine::prelude::*;
use assets::{Change, ModelId, Watcher};
use campaign::STATIONS;
use custom::{Kit, MapData};
use editor::{EdSound, Editor, EditorAction, EyeMeshes};
use horde::{EnemyKind, EnemyState, Horde, HordeEvent, HordeRecords, PlayerView};
use level::{Level, Mood};
use menu::{Menu, MenuInfo, PerfInfo, ResultChoice, Screen};
use settings::{bind_label, Action, Settings, VIEW_DISTANCES};
use sfx::Sfx;
use speedrun::{format_delta, format_time, Ghost, Medal, Records, Results, Run, SplitPopup};
use traps::{TrapState, CRUMBLE_DELAY, CRUMBLE_RETURN, SOUL_RETURN};

/// Bit qui marque les colliders de cibles ; les 32 bits bas contiennent l'index.
const TAG_TARGET: u64 = 1 << 32;
const TRACER_LIFE: f32 = 0.08;
const FIRE_INTERVAL: f32 = 0.14;
const RESPAWN_DELAY: f32 = 3.0;
const EMBER_COUNTS: [usize; 3] = [0, 120, 260];

const SPRINT_SPEED: f32 = 10.5;

// Capacités
const DASH_SPEED: f32 = 24.0;
const DASH_TIME: f32 = 0.16;
const DASH_CHARGES: f32 = 2.0;
const DASH_RECHARGE: f32 = 1.6;
const FLASH_DISTANCE: f32 = 7.5;
const FLASH_COOLDOWN: f32 = 6.0;
/// En défi, le flash revient plus vite (on doit ressortir de la crypte).
const FLASH_COOLDOWN_CHALLENGE: f32 = 3.0;
/// Portée de l'arme en défi : il faut s'approcher des cibles.
const CHALLENGE_RANGE: f32 = 32.0;
const JUMP_BUFFER: f32 = 0.15;
const SOUL_COLOR: Color = Color::linear(0.16, 0.85, 1.0);
/// Morts dans la même section avant d'afficher le guide.
const GUIDE_AFTER: u32 = 3;
/// Durée d'affichage d'un message sur les modèles.
const TOAST_TIME: f32 = 5.0;

struct Target {
    home: Vec3,
    position: Vec3,
    phase: f32,
    color: Color,
    collider: Option<ColliderId>,
    respawn_in: f32,
}

struct Tracer {
    from: Vec3,
    to: Vec3,
    life: f32,
}

struct Particle {
    position: Vec3,
    velocity: Vec3,
    life: f32,
    max_life: f32,
    size: f32,
    color: Color,
    gravity: f32,
}

struct Meshes {
    cube: MeshId,
    eye_body: MeshId,
    eye_iris: MeshId,
    gun: MeshId,
    gun_runes: MeshId,
    gauntlet: MeshId,
    flash: MeshId,
}

struct TrapMeshes {
    plate: MeshId,
    slab: MeshId,
    blade: MeshId,
    blade_edge: MeshId,
    specter: MeshId,
}

struct HordeMeshes {
    ghoul: MeshId,
    ghoul_eyes: MeshId,
    brute: MeshId,
    brute_eyes: MeshId,
    soul: MeshId,
}

/// Braise qui flotte dans l'air (ambiance).
struct Ember {
    position: Vec3,
    velocity: Vec3,
    life: f32,
    phase: f32,
}

/// Mode de jeu.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Mode {
    /// Arène libre : cibles qui réapparaissent, score.
    Arena,
    /// Parcours chronométré (numéro dans `STATIONS`).
    Station(usize),
    /// Carte créée dans l'éditeur (nom de fichier), mêmes règles que le défi.
    Custom(String),
    /// Survie contre des vagues de démons, dans l'arène.
    Horde,
}

impl Mode {
    /// Mode chronométré (station ou carte perso).
    fn timed(&self) -> bool {
        matches!(self, Mode::Station(_) | Mode::Custom(_))
    }

    /// Niveau utilisé par le mode (la Horde se joue dans l'arène).
    fn stage(&self) -> Mode {
        match self {
            Mode::Horde => Mode::Arena,
            m => m.clone(),
        }
    }
}

/// Fin de partie en mode Horde.
#[derive(Clone, Copy, Debug)]
struct HordeOver {
    wave: u32,
    kills: u32,
    score: u32,
    record: bool,
    best: HordeRecords,
}

const MAX_HEALTH: f32 = 100.0;

/// Un niveau chargé, avec son monde de collision et ses cibles.
struct Stage {
    world: CollisionWorld,
    level: Level,
    targets: Vec<Target>,
}

fn make_targets(level: &Level) -> Vec<Target> {
    let palette = [0xff3b1f, 0xffb22e, 0xff2a6a, 0x9bff3a, 0xc04dff].map(Color::hex);
    level
        .target_spots
        .iter()
        .enumerate()
        .map(|(i, &home)| Target {
            home,
            position: home,
            phase: i as f32 * 1.7,
            color: palette[i % palette.len()],
            collider: None,
            respawn_in: 0.0,
        })
        .collect()
}

struct FpsGame {
    // Niveau actif (les autres sont rangés dans `stash`)
    mode: Mode,
    stash: Vec<(Mode, Stage)>,
    // Cartes perso et éditeur
    kit: Kit,
    editor: Option<Editor>,
    /// On teste la carte de l'éditeur (Échap y revient, pas de record).
    testing: bool,
    custom_map: Option<MapData>,
    station_records: Vec<Records>,
    world: CollisionWorld,
    level: Level,
    /// Le décor à l'écran n'est plus celui de `level`.
    scene_changed: bool,
    meshes: Meshes,
    target_data: MeshData,
    player: CharacterController,
    camera: Camera,
    targets: Vec<Target>,
    tracers: Vec<Tracer>,
    particles: Vec<Particle>,
    embers: Vec<Ember>,
    rng: Rng,

    settings: Settings,
    menu: Menu,

    // Speedrun
    records: Records,
    run: Run,
    results: Option<Results>,
    /// Meilleure course, et enregistrement de la course en cours.
    ghost: Ghost,
    ghost_run: Ghost,
    /// Le joueur est sur un checkpoint verrouillé : il reste une cible derrière lui.
    locked: bool,
    /// Morts depuis le dernier checkpoint : au bout de quelques-unes, des lueurs montrent le chemin.
    section_deaths: u32,
    /// Mécanismes du niveau actif.
    traps: TrapState,
    trap_meshes: TrapMeshes,
    death_flash: f32,

    // Entrées / capacités
    jump_buffer: f32,
    fire_cooldown: f32,
    dash_charges: f32,
    flash_cooldown: f32,

    // Effets
    recoil: f32,
    muzzle_flash: f32,
    hit_marker: f32,
    bob_phase: f32,
    fov_kick: f32,
    roll: f32,
    land_dip: f32,
    screen_flash: f32,

    score: u32,
    shots: u32,
    hits: u32,
    debug: bool,

    // Son
    sfx: Sfx,
    sound_queue: Vec<(Sound, PlayParams)>,
    step_distance: f32,

    // Horde
    horde: Horde,
    horde_records: HordeRecords,
    horde_over: Option<HordeOver>,
    health: f32,
    hurt_flash: f32,
    shake: f32,
    heartbeat: f32,
    beat_timer: f32,
    /// Grand texte au centre (texte, temps écoulé).
    banner: Option<(String, f32)>,
    /// Points du dernier ennemi abattu (points, temps écoulé).
    kill_popup: Option<(u32, f32)>,
    /// Le menu était ouvert à l'image précédente (pour les sons d'ouverture / fermeture).
    menu_was_open: bool,
    /// Meshes des ennemis de la Horde.
    horde_meshes: HordeMeshes,
    /// Bout du canon dans le repère de l'arme.
    muzzle: Vec3,
    /// Modèles `.glb` surveillés (exports de Blender).
    watcher: Watcher,
    /// Messages sur les modèles, avec leur durée restante.
    toasts: Vec<(String, f32)>,
    /// Mode capture automatique (tests) : `FASTFPS_SCREENSHOT=chemin`, `FASTFPS_VIEW=menu|settings:N|game`.
    auto_screenshot: Option<(String, String)>,
    screenshot_taken: bool,
    /// Mesures de `FASTFPS_BENCH` : (durée de l'image, temps processeur) en ms.
    bench: Option<Vec<(f32, f32)>>,
}

fn apply_settings(ctx: &mut Context, s: &mut Settings) {
    ctx.set_vsync(s.vsync);
    s.msaa = ctx.set_msaa(s.msaa);
    ctx.set_quality(s.quality());
    ctx.set_fps_limit((s.fps_limit > 0).then_some(s.fps_limit as f32));
    ctx.set_fullscreen(s.fullscreen);
}

impl FpsGame {
    fn flash_cooldown_max(&self) -> f32 {
        if self.mode.timed() { FLASH_COOLDOWN_CHALLENGE } else { FLASH_COOLDOWN }
    }

    fn editing(&self) -> bool {
        self.editor.is_some() && !self.testing
    }

    /// Une course abandonnée compte quand même pour les meilleurs segments.
    fn leave_run(&mut self) {
        if self.mode.timed() && !self.testing && !self.run.finished && !self.run.splits.is_empty() {
            self.records.update_gold(&self.run.splits);
            self.records.save();
        }
    }

    /// Rend `stage` actif ; l'ancien niveau est rangé (sauf une carte perso, reconstruite à la demande).
    fn activate(&mut self, mode: Mode, mut stage: Stage) {
        std::mem::swap(&mut self.world, &mut stage.world);
        std::mem::swap(&mut self.level, &mut stage.level);
        std::mem::swap(&mut self.targets, &mut stage.targets);
        self.scene_changed = true;
        let old = std::mem::replace(&mut self.mode, mode);
        if !matches!(old, Mode::Custom(_)) {
            self.stash.push((old.stage(), stage));
        }
    }

    /// Lance (ou relance) l'arène, la Horde ou une station depuis le début.
    fn start(&mut self, ctx: &mut Context, mode: Mode) {
        self.leave_run();
        self.testing = false;
        let wanted = mode.stage();
        if wanted != self.mode.stage() {
            if let Some(i) = self.stash.iter().position(|(m, _)| *m == wanted) {
                let (_, stage) = self.stash.remove(i);
                self.activate(mode.clone(), stage);
            } else if let Mode::Station(i) = wanted {
                // Construite à la première visite, puis gardée de côté.
                let mut world = CollisionWorld::new();
                let level = STATIONS[i].build(Some(ctx), &mut world);
                let targets = make_targets(&level);
                self.activate(mode.clone(), Stage { world, level, targets });
            }
        }
        self.mode = mode;
        self.reset();
    }

    // ---- Son ---------------------------------------------------------------------

    /// Plateformes mobiles, dalles fragiles, âmes et lames, lissées entre deux pas fixes.
    fn draw_traps(&self, frame: &mut Frame, alpha: f32, step: f32, t: f32) {
        let traps = &self.level.traps;
        let m = &self.trap_meshes;
        let clock = self.traps.clock - step + step * alpha;
        let rail = Color::hex(0xff5a2a).with_alpha(0.35);
        for mover in &traps.movers {
            let at = mover.path.at(clock);
            frame.draw(m.plate, Mat4::from_scale_rotation_translation(mover.size, Quat::IDENTITY, at), Color::WHITE);
            // Liseré lumineux : on voit la plateforme de loin
            let band = vec3(mover.size.x + 0.05, 0.09, mover.size.z + 0.05);
            let band = Mat4::from_scale_rotation_translation(band, Quat::IDENTITY, at + Vec3::Y * 0.08);
            frame.draw_emissive(self.meshes.cube, band, Color::hex(0xffa23a), 0.9);
            frame.line(mover.path.a, mover.path.b, rail);
        }
        for (i, slab) in traps.crumbles.iter().enumerate() {
            let crack = self.traps.cracks[i];
            let (mut at, mut size, mut glow) = (slab.center, slab.size, 0.0);
            if crack >= CRUMBLE_DELAY {
                let gone = crack - CRUMBLE_DELAY;
                let back = gone - (CRUMBLE_RETURN - 0.35);
                if back > 0.0 {
                    size *= (back / 0.35).clamp(0.05, 1.0); // elle se reforme
                } else if gone < 0.9 {
                    at.y -= gone * gone * 14.0; // elle tombe
                } else {
                    continue;
                }
            } else if crack >= 0.0 {
                // Elle tremble et rougeoie avant de céder
                glow = crack / CRUMBLE_DELAY;
                at += vec3((t * 71.0).sin(), (t * 93.0).sin() * 0.4, (t * 83.0).sin()) * 0.05 * glow;
            }
            let tr = Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at);
            frame.draw_emissive(m.slab, tr, Color::WHITE.lerp(Color::hex(0xff5a1a), glow), glow * 0.7);
        }
        for (i, &at) in traps.souls.iter().enumerate() {
            let left = self.traps.souls[i];
            let bob = Vec3::Y * (0.12 * (t * 2.2 + i as f32).sin());
            let spin = Quat::from_rotation_y(t * 1.8 + i as f32) * Quat::from_rotation_x(0.35);
            if left > 0.0 {
                // Braise qui se ravive
                let s = 0.35 + 0.5 * (1.0 - left / SOUL_RETURN);
                let tr = Mat4::from_scale_rotation_translation(Vec3::splat(s), spin, at);
                frame.draw_emissive(self.horde_meshes.soul, tr, SOUL_COLOR.scale(0.35), 0.4);
            } else {
                let tr = Mat4::from_scale_rotation_translation(Vec3::splat(1.9), spin, at + bob);
                frame.draw_emissive(self.horde_meshes.soul, tr, SOUL_COLOR, 1.0);
                frame.point_light(at + bob, SOUL_COLOR, 2.6, 11.0);
            }
        }
        for blade in &traps.blades {
            let at = blade.path.at(clock);
            let face = Quat::from_rotation_arc(Vec3::Z, blade.axis);
            let tr = Mat4::from_scale_rotation_translation(Vec3::splat(blade.radius), face * Quat::from_rotation_z(t * 11.0), at);
            frame.draw(m.blade, tr, Color::WHITE);
            frame.draw_emissive(m.blade_edge, tr, Color::WHITE, 0.95);
            frame.point_light(at, Color::hex(0xff3a18), 1.4, 6.0);
            frame.line(blade.path.a, blade.path.b, rail);
        }
    }

    /// Chemin conseillé jusqu'au prochain checkpoint, si le joueur bloque.
    fn guide(&self) -> Option<&[Vec3]> {
        let on = self.settings.show_hints && self.section_deaths >= GUIDE_AFTER;
        let section = self.level.route.get(self.run.checkpoint).filter(|r| on && !r.is_empty())?;
        Some(section)
    }

    fn draw_guide(&self, frame: &mut Frame, t: f32) {
        let Some(points) = self.guide() else { return };
        let gold = Color::hex(0xffc85a);
        let mut from = self.level.checkpoints[self.run.checkpoint].0;
        let mut walked = 0.0;
        for &to in points {
            // Une lueur tous les deux mètres, parcourues par une vague de lumière
            let length = from.distance(to);
            let count = (length / 2.0).ceil().max(1.0) as usize;
            for i in 0..count {
                let k = i as f32 / count as f32;
                let wave = ((walked + length * k) * 0.35 - t * 5.0).sin().max(0.0);
                let at = from.lerp(to, k) + Vec3::Y * 0.9;
                let tr = Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(0.05 + 0.07 * wave));
                frame.draw_emissive(self.meshes.flash, tr, gold, 0.6 + 0.4 * wave);
            }
            walked += length;
            from = to;
        }
    }

    /// Fantôme du record, effacé quand il gêne la vue.
    fn draw_ghost(&self, frame: &mut Frame, t: f32) {
        if !self.settings.show_ghost || !self.run.running {
            return;
        }
        let Some((at, dir)) = self.ghost.at(self.run.time) else { return };
        let away = at.distance(self.player.position);
        if away < 2.0 {
            return;
        }
        let yaw = if dir.x.abs() + dir.z.abs() > 0.05 { (-dir.x).atan2(-dir.z) } else { 0.0 };
        let glow = 0.55 + 0.1 * (t * 5.0).sin();
        let size = Vec3::splat(((away - 2.0) / 1.5).clamp(0.2, 1.0));
        let tr = Mat4::from_scale_rotation_translation(size, Quat::from_rotation_y(yaw), at);
        frame.draw_emissive(self.trap_meshes.specter, tr, Color::WHITE, glow);
        frame.point_light(at + Vec3::Y, Color::hex(0x6ad0ff), 1.0, 5.0);
    }

    /// Dessine les ennemis, leurs projectiles et les âmes à ramasser.
    fn draw_horde(&self, frame: &mut Frame, t: f32) {
        let m = &self.horde_meshes;
        for e in &self.horde.enemies {
            let hurt = e.hurt > 0.0;
            let (tint, emissive) = if hurt { (Color::WHITE.scale(2.0), 0.8) } else { (Color::WHITE, 0.0) };
            // Sortie de terre / apparition
            let rise = match e.state {
                EnemyState::Spawning(left) => (left / 0.7).clamp(0.0, 1.0),
                _ => 0.0,
            };
            let windup = matches!(e.state, EnemyState::Windup(_));
            match e.kind {
                EnemyKind::Ghoul | EnemyKind::Brute => {
                    let st = horde::stats(e.kind);
                    let moving = e.vel.length() > 0.5;
                    let bob = if moving { (e.anim * 12.0).sin().abs() * 0.06 } else { 0.0 };
                    // Prend son élan (penché en arrière) puis frappe (penché en avant)
                    let lean = match e.state {
                        EnemyState::Windup(_) => 0.35,
                        EnemyState::Recover(_) => -0.25,
                        _ => 0.0,
                    };
                    let rot = Quat::from_rotation_y(e.facing) * Quat::from_rotation_x(lean);
                    let pos = e.pos + Vec3::Y * (bob - rise * st.height);
                    let tr = Mat4::from_rotation_translation(rot, pos);
                    let (body, eyes) = if e.kind == EnemyKind::Ghoul { (m.ghoul, m.ghoul_eyes) } else { (m.brute, m.brute_eyes) };
                    frame.draw_emissive(body, tr, tint, emissive);
                    frame.draw_emissive(eyes, tr, Color::WHITE, 1.0);
                    if windup {
                        frame.point_light(e.center() + Vec3::Y * 0.3, Color::hex(0xff3a1a), 2.5, 5.0);
                    }
                    // Barre de vie au-dessus des brutes
                    if e.kind == EnemyKind::Brute && e.hp_fraction() < 1.0 {
                        let top = e.pos + Vec3::Y * (st.height + 0.5);
                        let right = self.camera.right() * 0.8;
                        frame.line(top - right, top + right, Color::BLACK.with_alpha(0.6));
                        frame.line(top - right, top - right + right * 2.0 * e.hp_fraction(), Color::hex(0xff3b2f));
                    }
                }
                EnemyKind::Eye => {
                    let to_cam = (self.camera.position - e.pos).normalize_or_zero();
                    let rot = Quat::from_rotation_arc(Vec3::Z, to_cam);
                    let scale = 1.2 * (1.0 - rise * 0.8);
                    let tr = Mat4::from_scale_rotation_translation(Vec3::splat(scale), rot, e.pos);
                    frame.draw_emissive(self.meshes.eye_body, tr, tint, emissive.max(0.05));
                    let iris = if windup { Color::hex(0xffe066) } else { Color::hex(0xff5a1f) };
                    frame.draw_emissive(self.meshes.eye_iris, tr, iris, 1.0);
                    frame.point_light(e.pos + to_cam, iris, if windup { 2.5 } else { 1.0 }, 6.0);
                }
            }
        }
        for p in &self.horde.projectiles {
            let s = 0.32 + 0.05 * (t * 30.0).sin();
            let tr = Mat4::from_scale_rotation_translation(Vec3::splat(s), Quat::from_rotation_y(t * 9.0), p.pos);
            frame.draw_emissive(self.meshes.flash, tr, Color::hex(0xff7a2a), 1.0);
            frame.point_light(p.pos, Color::hex(0xff6a2a), 2.0, 7.0);
        }
        for pk in &self.horde.pickups {
            let pos = pk.pos + Vec3::Y * (0.2 * (t * 2.5).sin());
            let tr = Mat4::from_rotation_translation(Quat::from_rotation_y(t * 1.5), pos);
            let blink = pk.life > 5.0 || (t * 8.0).sin() > 0.0;
            if blink {
                frame.draw_emissive(m.soul, tr, Color::hex(0xff4a5a), 0.9);
                frame.point_light(pos, Color::hex(0xff4a5a), 1.5, 6.0);
            }
        }
    }

    /// Pas, sauts, atterrissages, glissades…
    fn movement_sounds(&mut self, ev: &MoveEvents, dt: f32) {
        let speed = self.player.horizontal_speed();
        let grounded = self.player.is_grounded();
        let wall = self.player.is_wall_running();
        let walking = grounded && !self.player.is_sliding() && speed > 1.5;
        if walking || wall {
            self.step_distance += speed * dt;
            let stride = if wall { 1.9 } else if speed > 8.0 { 2.7 } else { 2.2 };
            if self.step_distance >= stride {
                self.step_distance = 0.0;
                let s = self.sfx.any(|s| &s.steps);
                let pitch = self.sfx.vary(if wall { 1.15 } else { 1.0 });
                self.sound(s, (0.16 + speed * 0.012).min(0.32), pitch);
            }
        } else if grounded {
            self.step_distance = 1.5; // le prochain pas arrive vite
        }
        let cloth = |g: &mut Self, vol: f32, pitch: f32| {
            let s = g.sfx.any(|s| &s.cloth);
            let p = g.sfx.vary(pitch);
            g.sound(s, vol, p);
        };
        let step = |g: &mut Self, vol: f32, pitch: f32| {
            let s = g.sfx.any(|s| &s.steps);
            let p = g.sfx.vary(pitch);
            g.sound(s, vol, p);
        };
        if ev.jumped {
            cloth(self, 0.3, 1.0);
            step(self, 0.2, 1.0);
        }
        if ev.air_jumped {
            let s = self.sfx.force[0].clone();
            self.sound(s, 0.22, 1.8);
            cloth(self, 0.25, 1.2);
        }
        if ev.wall_jumped {
            step(self, 0.3, 1.1);
            cloth(self, 0.35, 1.0);
        }
        if ev.landed && ev.land_speed > 3.0 {
            let v = ((ev.land_speed - 3.0) / 18.0).clamp(0.1, 0.6);
            let s = self.sfx.thud.clone();
            let p = self.sfx.vary(0.9);
            self.sound(s, v, p);
            if ev.land_speed > 15.0 {
                let s = self.sfx.boom[0].clone();
                self.sound(s, 0.25, 1.8);
            }
        }
        if ev.slide_started {
            let s = self.sfx.scratch.clone();
            self.sound(s, 0.35, 0.6);
        }
        if ev.wall_run_started {
            cloth(self, 0.3, 1.3);
        }
        if ev.mantled {
            cloth(self, 0.3, 0.9);
            step(self, 0.25, 0.9);
        }
    }

    /// Un pas du mode Horde : IA, dégâts, sons et effets.
    fn update_horde(&mut self, dt: f32) {
        let view = PlayerView { feet: self.player.position, eye: self.player.eye_position(), velocity: self.player.velocity };
        let spawns = self.level.spawn_points.clone();
        let events = self.horde.update(&self.world, view, &spawns, dt);
        for e in events {
            match e {
                HordeEvent::WaveIncoming => {
                    let s = self.sfx.tick.clone();
                    self.sound_ui(s, 0.5);
                }
                HordeEvent::WaveStarted(n) => {
                    self.banner = Some((format!("Vague {n}"), 0.0));
                    let s = self.sfx.bong.clone();
                    self.sound_ui(s, 0.8);
                    let s = self.sfx.boom[0].clone();
                    self.sound(s, 0.4, 0.5);
                }
                HordeEvent::WaveCleared(n) => {
                    self.banner = Some((format!("Vague {n} repoussee"), 0.0));
                    let s = self.sfx.confirm_big.clone();
                    self.sound_ui(s, 0.7);
                    self.health = (self.health + 25.0).min(MAX_HEALTH);
                }
                HordeEvent::Spawned(pos, kind) => {
                    let up = if kind == EnemyKind::Eye { Vec3::ZERO } else { Vec3::Y };
                    self.burst(pos + up * 0.2, Vec3::Y, 16, Color::hex(0x3a0808), 5.0, 8.0);
                    let s = self.sfx.boom[0].clone();
                    self.sound_at(s, pos, 0.4, 1.4);
                }
                HordeEvent::Windup(pos, kind) => {
                    let (s, vol, pitch) = match kind {
                        EnemyKind::Ghoul => (self.sfx.any(|s| &s.slash), 0.35, 1.3),
                        EnemyKind::Brute => (self.sfx.boom[0].clone(), 0.5, 0.8),
                        EnemyKind::Eye => (self.sfx.force[0].clone(), 0.25, 0.5),
                    };
                    self.sound_at(s, pos, vol, pitch);
                }
                HordeEvent::PlayerHit { damage, from, knockback } => self.hurt_player(damage, from, knockback),
                HordeEvent::Shot(pos) => {
                    let s = self.sfx.any(|s| &s.laser);
                    self.sound_at(s, pos, 0.5, 0.55);
                }
                HordeEvent::Explosion(pos) => {
                    self.burst(pos, Vec3::Y, 14, Color::hex(0xff7a2a), 5.0, 6.0);
                    let s = self.sfx.boom[0].clone();
                    self.sound_at(s, pos, 0.45, 1.6);
                }
                HordeEvent::Healed(pos, heal) => {
                    self.health = (self.health + heal).min(MAX_HEALTH);
                    self.burst(pos, Vec3::Y, 12, Color::hex(0xff5a6a), 3.0, -2.0);
                    let s = self.sfx.glass.clone();
                    self.sound_ui(s, 0.6);
                }
            }
        }
        // Le joueur ne traverse pas les ennemis au sol.
        // Ce sont surtout les ennemis qui s'écartent : un joueur immobile ne doit pas être
        // poussé (vers la lave, un tremplin…). Aucun déplacement ne fait entrer dans un mur.
        let r = self.player.radius;
        let player_height = self.player.current_height();
        for e in &mut self.horde.enemies {
            if e.kind == EnemyKind::Eye {
                continue;
            }
            let st = horde::stats(e.kind);
            let mut d = self.player.position - e.pos;
            let dy = d.y;
            d.y = 0.0;
            let min = st.radius + r;
            let len = d.length();
            if len < min && dy > -1.8 && dy < st.height {
                let n = if len > 1e-3 { d / len } else { Vec3::X };
                let overlap = min - len;
                let enemy_to = e.body.position - n * overlap * 0.75;
                if !e.body.overlaps_at(&self.world, enemy_to, e.body.current_height()) {
                    e.body.position = enemy_to;
                    e.pos = enemy_to;
                }
                let player_to = self.player.position + n * overlap * 0.25;
                if !self.player.overlaps_at(&self.world, player_to, player_height) {
                    self.player.position = player_to;
                }
            }
        }
        // Battement de cœur quand la vie est basse
        if self.health < 30.0 && self.horde_over.is_none() {
            self.beat_timer -= dt;
            if self.beat_timer <= 0.0 {
                self.beat_timer = 0.9;
                let s = self.sfx.thud.clone();
                self.sound_ui(s, 0.45);
            }
        }
    }

    /// Joue les sons demandés par l'éditeur.
    fn editor_sounds(&mut self) {
        let list = self.editor.as_mut().map(|e| std::mem::take(&mut e.sounds)).unwrap_or_default();
        for s in list {
            let (snd, vol) = match s {
                EdSound::Place => (self.sfx.drop.clone(), 0.6),
                EdSound::Delete => (self.sfx.ui_close.clone(), 0.6),
                EdSound::Undo => (self.sfx.ui_back.clone(), 0.6),
                EdSound::Rotate => (self.sfx.ui_toggle.clone(), 0.5),
                EdSound::Select => (self.sfx.tick.clone(), 0.5),
                EdSound::Save => (self.sfx.confirm.clone(), 0.6),
                EdSound::Click => (self.sfx.ui_click.clone(), 0.5),
            };
            self.sound_ui(snd, vol);
        }
    }

    fn sound(&mut self, s: Sound, volume: f32, pitch: f32) {
        self.sound_queue.push((s, PlayParams { volume, pitch, ..Default::default() }));
    }

    fn sound_at(&mut self, s: Sound, at: Vec3, volume: f32, pitch: f32) {
        self.sound_queue.push((s, PlayParams { volume, pitch, position: Some(at), ..Default::default() }));
    }

    fn sound_ui(&mut self, s: Sound, volume: f32) {
        self.sound_queue.push((s, PlayParams { volume, bus: Bus::Ui, ..Default::default() }));
    }

    fn flush_sounds(&mut self, ctx: &mut Context) {
        for (s, p) in self.sound_queue.drain(..) {
            ctx.audio().play(&s, p);
        }
    }

    /// Dégâts reçus (mode Horde).
    fn hurt_player(&mut self, damage: f32, from: Vec3, knockback: Vec3) {
        if self.horde_over.is_some() {
            return;
        }
        self.health -= damage;
        self.hurt_flash = 0.35;
        self.shake = (self.shake + damage * 0.02).min(0.5);
        let s = self.sfx.any(|s| &s.slash);
        let p = self.sfx.vary(0.8);
        self.sound_at(s, from, 0.7, p);
        let s = self.sfx.thud.clone();
        self.sound(s, 0.5, 0.7);
        if knockback != Vec3::ZERO {
            let v = self.player.velocity;
            self.player.launch(Vec3::new(v.x * 0.3 + knockback.x, knockback.y.max(v.y), v.z * 0.3 + knockback.z));
        }
        if self.health <= 0.0 {
            self.health = 0.0;
            let mut best = self.horde_records;
            let record = best.submit(self.horde.wave, self.horde.score, self.horde.kills);
            best.save();
            self.horde_records = best;
            self.horde_over = Some(HordeOver {
                wave: self.horde.wave,
                kills: self.horde.kills,
                score: self.horde.score,
                record,
                best,
            });
            let s = self.sfx.boom[1].clone();
            self.sound(s, 0.8, 0.5);
        }
    }

    /// Lance une carte perso (`testing` : depuis l'éditeur).
    fn start_custom(&mut self, map: MapData, testing: bool) {
        self.leave_run();
        let mut world = CollisionWorld::new();
        let level = custom::build(&map, &self.kit, &mut world);
        let targets = make_targets(&level);
        self.activate(Mode::Custom(map.file_name()), Stage { world, level, targets });
        self.custom_map = Some(map);
        self.testing = testing;
        self.reset();
    }

    /// Ouvre l'éditeur sur une carte (`None` = nouvelle carte).
    fn open_editor(&mut self, file: Option<String>) {
        let map = match file.and_then(|f| MapData::load(&f)) {
            Some(map) => map,
            None => {
                let map = MapData::new(&custom::new_name());
                let _ = map.save(); // apparaît tout de suite dans « Mes cartes »
                map
            }
        };
        self.editor = Some(Editor::new(map, &self.kit));
        self.testing = false;
        self.results = None;
        self.menu.screen = Screen::Hidden;
    }

    fn handle_editor_action(&mut self, ctx: &mut Context, action: EditorAction) {
        match action {
            EditorAction::None => {}
            EditorAction::Test => {
                if let Some(editor) = &mut self.editor {
                    editor.save();
                    let map = editor.map.clone();
                    self.start_custom(map, true);
                    ctx.set_cursor_grab(true);
                }
            }
            EditorAction::Quit => {
                if let Some(mut editor) = self.editor.take() {
                    editor.save();
                }
                self.testing = false;
                if matches!(self.mode, Mode::Custom(_)) {
                    self.start(ctx, Mode::Arena); // on ne laisse pas un test en cours derrière le menu
                }
                self.menu.open();
                self.menu.open_maps();
                ctx.set_cursor_grab(false);
            }
        }
    }

    /// Fin d'un test : retour à l'éditeur, caméra à l'endroit où l'on jouait.
    fn back_to_editor(&mut self, ctx: &mut Context) {
        self.testing = false;
        self.results = None;
        if let Some(editor) = &mut self.editor {
            editor.camera.position = self.camera.position;
            editor.camera.yaw = self.camera.yaw;
            editor.camera.pitch = self.camera.pitch;
            editor.camera.roll = 0.0;
        }
        ctx.set_cursor_grab(true);
    }

    /// Ferme l'écran de fin de course.
    fn close_results(&mut self) {
        self.results = None;
        if !self.testing {
            self.menu.open();
        }
    }

    /// Recommence le mode en cours.
    fn restart(&mut self, ctx: &mut Context) {
        match self.mode.clone() {
            Mode::Custom(_) => {
                if let Some(map) = self.custom_map.clone() {
                    self.start_custom(map, self.testing);
                }
            }
            mode => self.start(ctx, mode),
        }
    }

    /// Remet le niveau actif à zéro (cibles, joueur, chrono).
    fn reset(&mut self) {
        self.records = match &self.mode {
            Mode::Station(i) => STATIONS[*i].records(),
            Mode::Custom(file) => Records::load_map(file),
            Mode::Arena | Mode::Horde => Records::default(),
        };
        self.ghost = if self.mode.timed() { Ghost::load(&self.records) } else { Ghost::default() };
        self.ghost_run = Ghost::default();
        self.locked = false;
        self.section_deaths = 0;
        self.traps = TrapState::new(&self.level.traps);
        self.level.traps.place_movers(&mut self.world, 0.0);
        let horde = self.mode == Mode::Horde;
        for i in 0..self.targets.len() {
            if let Some(id) = self.targets[i].collider.take() {
                self.world.remove(id);
            }
            if horde {
                self.targets[i].respawn_in = f32::INFINITY; // pas de cibles en Horde
            } else {
                self.spawn_target(i);
            }
        }
        self.horde = Horde::new(self.rng.next_u32() as u64);
        self.horde_over = None;
        self.health = MAX_HEALTH;
        self.hurt_flash = 0.0;
        self.shake = 0.0;
        self.player.teleport(self.level.spawn);
        self.camera.yaw = self.level.spawn_yaw;
        self.camera.pitch = 0.0;
        self.dash_charges = DASH_CHARGES;
        self.flash_cooldown = 0.0;
        self.jump_buffer = 0.0;
        self.particles.clear();
        self.tracers.clear();
        self.score = 0;
        self.shots = 0;
        self.hits = 0;
        self.run = Run::default();
        self.results = None;
        self.menu.screen = Screen::Hidden;
        self.menu.started = true;
    }

    /// Une cible du défi vient d'être détruite : temps intermédiaire, fin de course éventuelle.
    fn challenge_split(&mut self) {
        self.run.running = true;
        let t = self.run.time;
        self.run.splits.push(t);
        let index = self.run.splits.len() - 1;
        self.run.popup = Some(SplitPopup {
            index,
            time: t,
            delta: self.records.delta(index, t),
            gold: self.records.is_gold(index, &self.run.splits),
            shown: 0.0,
        });
        let gold = self.run.popup.is_some_and(|p| p.gold);
        if self.run.splits.len() == self.targets.len() {
            self.run.finished = true;
            self.run.running = false;
            let previous_best = self.records.best();
            // Un test depuis l'éditeur ne compte pas dans les records.
            let rank = if self.testing {
                None
            } else {
                let rank = self.records.submit(t, self.run.deaths, &self.run.splits);
                self.records.save();
                if rank == Some(0) {
                    self.ghost_run.save(&self.records);
                }
                if let Mode::Station(i) = self.mode {
                    self.station_records[i] = STATIONS[i].records();
                }
                rank
            };
            self.results = Some(self.results_for(t, rank, previous_best));
            let s = self.sfx.confirm_big.clone();
            self.sound_ui(s, 0.9);
            if rank == Some(0) {
                let s = self.sfx.record.clone();
                self.sound_ui(s, 0.8);
            }
        } else if gold {
            let s = self.sfx.glass.clone();
            self.sound_ui(s, 0.6);
        }
    }

    fn results_for(&self, time: f32, rank: Option<usize>, previous_best: Option<f32>) -> Results {
        let (medal, next_medal, has_next) = match self.mode {
            Mode::Station(i) => {
                let medal = STATIONS[i].medal(time);
                (medal, STATIONS[i].next_medal(medal), i + 1 < STATIONS.len())
            }
            _ => (None, None, false),
        };
        Results { time, deaths: self.run.deaths, rank, previous_best, medal, next_medal, has_next }
    }

    /// Astuce de la zone où se trouve le joueur, avec le nom des touches.
    fn current_hint(&self, input: &Input) -> Option<String> {
        let p = self.player.position;
        let (_, _, text) = self.level.hints.iter().find(|(c, r, _)| {
            Vec3::new(p.x - c.x, 0.0, p.z - c.z).length() < *r && (p.y - c.y).abs() < 4.0
        })?;
        let key = |a: Action| bind_label(input, self.settings.bind(a));
        Some(
            text.replace("{dash}", &key(Action::Dash))
                .replace("{flash}", &key(Action::Flash))
                .replace("{jump}", &key(Action::Jump))
                .replace("{crouch}", &key(Action::Crouch)),
        )
    }

    fn spawn_target(&mut self, i: usize) {
        let t = &mut self.targets[i];
        t.position = t.home;
        t.collider = Some(self.world.add_mesh(
            &self.target_data,
            Mat4::from_translation(t.position),
            TAG_TARGET | i as u64,
        ));
    }

    /// Direction de déplacement voulue (horizontale) et axe avant/arrière.
    fn wish(&self, input: &Input) -> (Vec3, f32) {
        let s = &self.settings;
        let axis = |neg: Action, pos: Action| {
            (s.down(input, pos) as i32 - s.down(input, neg) as i32) as f32
        };
        let forward = axis(Action::Back, Action::Forward);
        let strafe = axis(Action::Left, Action::Right);
        let wish = self.camera.flat_forward() * forward + self.camera.right() * strafe;
        (wish.normalize_or_zero(), forward)
    }

    fn view_model_matrix(&self) -> Mat4 {
        let speed = (self.player.horizontal_speed() / self.player.settings.walk_speed).min(1.5);
        let bob = if self.settings.head_bob && self.player.is_grounded() {
            vec3(self.bob_phase.sin() * 0.012, -(self.bob_phase.cos().abs()) * 0.014, 0.0) * speed
        } else {
            Vec3::ZERO
        };
        let slide = if self.player.is_sliding() { vec3(-0.03, -0.03, 0.0) } else { Vec3::ZERO };
        self.camera.world_matrix()
            * Mat4::from_translation(vec3(0.15, -0.14, -0.38) + bob + slide + vec3(0.0, 0.0, self.recoil * 0.05))
            * Mat4::from_rotation_x(self.recoil * 0.12)
            * Mat4::from_rotation_z(if self.player.is_sliding() { 0.25 } else { 0.0 })
            * Mat4::from_scale(Vec3::splat(0.48))
    }

    fn burst(&mut self, at: Vec3, dir: Vec3, count: usize, color: Color, speed: f32, gravity: f32) {
        for _ in 0..count {
            let d = (dir + self.rng.unit_vector() * 0.9).normalize_or_zero();
            let life = self.rng.range(0.35, 0.8);
            self.particles.push(Particle {
                position: at,
                velocity: d * speed * self.rng.range(0.5, 1.2),
                life,
                max_life: life,
                size: self.rng.range(0.06, 0.16),
                color,
                gravity,
            });
        }
    }

    fn fire(&mut self) {
        self.shots += 1;
        self.recoil = (self.recoil + 0.7).min(1.4);
        self.muzzle_flash = 0.05;

        let spread = self.rng.unit_vector() * 0.003;
        let ray = Ray::new(self.camera.position, self.camera.forward() + spread);
        let muzzle = self.view_model_matrix().transform_point3(self.muzzle);
        self.recoil = (self.recoil + 0.2).min(1.6);

        // Coup de feu : explosion « croquante » + déclic métallique
        let s = self.sfx.any(|s| &s.gun);
        let p = self.sfx.vary(1.35);
        self.sound(s, 0.42, p);
        let s = self.sfx.gun_click.clone();
        self.sound(s, 0.16, 1.4);

        let challenge = self.mode.timed();
        let range = if challenge { CHALLENGE_RANGE } else { 400.0 };

        // Mode Horde : un ennemi plus proche que le décor prend le coup.
        if self.mode == Mode::Horde {
            let wall = self.world.raycast(&ray, range).map_or(range, |h| h.distance);
            if let Some((i, _, point)) = self.horde.raycast(&ray, wall) {
                self.hits += 1;
                self.hit_marker = 0.12;
                self.burst(point, -ray.direction, 6, Color::hex(0x8a1410), 4.0, 14.0);
                let s = self.sfx.any(|s| &s.slime);
                let p = self.sfx.vary(1.5);
                self.sound_at(s, point, 0.45, p);
                if let Some(kill) = self.horde.damage(i, 1.0) {
                    let big = kill.kind == EnemyKind::Brute;
                    self.burst(kill.pos, Vec3::Y, if big { 40 } else { 22 }, Color::hex(0x6a0a0a), 7.0, 16.0);
                    self.burst(kill.pos, Vec3::Y, 12, Color::hex(0xff7a2a), 5.0, 4.0);
                    let s = self.sfx.any(|s| &s.gun);
                    self.sound_at(s, kill.pos, 0.6, if big { 0.5 } else { 0.7 });
                    let s = self.sfx.tick.clone();
                    self.sound_ui(s, 0.5);
                    self.hit_marker = 0.2;
                    self.kill_popup = Some((kill.score, 0.0));
                }
                self.tracers.push(Tracer { from: muzzle, to: point, life: TRACER_LIFE });
                return;
            }
        }

        let end = match self.world.raycast(&ray, range) {
            Some(hit) if hit.user & TAG_TARGET != 0 => {
                let i = (hit.user & 0xffff_ffff) as usize;
                if let Some(id) = self.targets[i].collider.take() {
                    self.world.remove(id);
                }
                // En défi, une cible détruite le reste.
                self.targets[i].respawn_in = if challenge { f32::INFINITY } else { RESPAWN_DELAY };
                if challenge && !self.run.finished {
                    self.challenge_split();
                }
                let (pos, color) = (self.targets[i].position, self.targets[i].color);
                self.burst(pos, Vec3::Y, 18, Color::hex(0x6a0a0a), 7.0, 18.0);
                self.burst(pos, Vec3::Y, 12, color, 5.0, 6.0);
                self.score += 1;
                self.hits += 1;
                self.hit_marker = 0.15;
                let s = self.sfx.any(|s| &s.slime);
                self.sound_at(s, pos, 0.7, 1.0);
                let s = self.sfx.any(|s| &s.gun);
                self.sound_at(s, pos, 0.45, 0.65);
                let s = self.sfx.tick.clone();
                self.sound_ui(s, 0.45);
                hit.point
            }
            Some(hit) => {
                self.burst(hit.point, hit.normal, 7, Color::hex(0xffa040), 4.5, 18.0);
                let s = self.sfx.any(|s| &s.impact);
                let p = self.sfx.vary(0.9);
                self.sound_at(s, hit.point, 0.35, p);
                hit.point
            }
            None => ray.at(range),
        };
        self.tracers.push(Tracer { from: muzzle, to: end, life: TRACER_LIFE });
    }

    fn try_dash(&mut self, input: &Input) {
        if self.dash_charges < 1.0 || self.player.is_mantling() {
            return;
        }
        let (wish, _) = self.wish(input);
        let dir = if wish == Vec3::ZERO { self.camera.flat_forward() } else { wish };
        self.player.dash(dir + Vec3::Y * 0.08, DASH_SPEED, DASH_TIME);
        self.dash_charges -= 1.0;
        self.fov_kick = 12.0;
        let at = self.player.position + Vec3::Y;
        self.burst(at, -dir, 10, Color::hex(0xff3b2f), 4.0, 0.0);
        let s = self.sfx.any(|s| &s.thruster);
        let p = self.sfx.vary(1.35);
        self.sound(s, 0.45, p);
    }

    fn try_flash(&mut self, input: &Input) {
        if self.flash_cooldown > 0.0 {
            return;
        }
        let (wish, _) = self.wish(input);
        let dir = if wish == Vec3::ZERO { self.camera.flat_forward() } else { wish };
        let from = self.player.position + Vec3::Y;
        if let Some(to) = self.player.blink(&self.world, dir, FLASH_DISTANCE) {
            self.flash_cooldown = self.flash_cooldown_max();
            self.screen_flash = 0.18;
            let gold = Color::hex(0xffb03b);
            self.burst(from, Vec3::Y, 18, gold, 3.0, -2.0);
            self.burst(to + Vec3::Y, Vec3::Y, 14, gold, 2.0, -2.0);
            let s = self.sfx.force[1].clone();
            self.sound(s, 0.5, 1.5);
            let s = self.sfx.glitch.clone();
            self.sound(s, 0.3, 1.0);
        } else {
            let s = self.sfx.error.clone();
            self.sound_ui(s, 0.35); // aucun point d'arrivée possible
        }
    }

    fn movement_state(&self) -> Option<&'static str> {
        if self.player.is_dashing() {
            Some("Dash")
        } else if self.player.is_mantling() {
            Some("Escalade")
        } else if self.player.is_wall_running() {
            Some("Wall run")
        } else if self.player.is_sliding() {
            Some("Glissade")
        } else {
            None
        }
    }

    fn draw_hud(&self, ctx: &Context, frame: &mut Frame) {
        let screen = frame.screen_size();
        let k = (screen.y / 720.0).max(0.75);
        let font = (2.0 * k).round().max(1.0);
        let c = screen * 0.5;

        frame.vignette(0.65, Color::hex(0x0e0204));
        menu::draw_crosshair(frame, c, &self.settings, self.recoil * 4.0, self.hit_marker > 0.0);

        // FPS (en haut à gauche)
        if self.settings.show_fps {
            let fps = ctx.time().fps();
            let color = if fps >= 100.0 {
                Color::hex(0x7dff8a)
            } else if fps >= 50.0 {
                Color::hex(0xffd75d)
            } else {
                Color::hex(0xff6b5d)
            };
            frame.text_shadowed(14.0 * k, 12.0 * k, font, color, &format!("{fps:.0} FPS"));
        }

        if self.mode == Mode::Arena {
            // Score (en haut à droite)
            let accuracy = if self.shots > 0 { self.hits * 100 / self.shots } else { 0 };
            let score = format!("Score {}   Precision {}%", self.score, accuracy);
            let w = Frame::text_width(&score, font);
            frame.text_shadowed(screen.x - w - 14.0 * k, 12.0 * k, font, Color::WHITE, &score);
        } else {
            if self.mode == Mode::Horde {
                self.draw_horde_hud(frame, k, font);
            } else {
                self.draw_speedrun_hud(ctx, frame, k, font);
            }
        }

        // État du mouvement + vitesse (sous le réticule)
        let mut y = c.y + 34.0 * k;
        if let Some(state) = self.movement_state() {
            let w = Frame::text_width(state, font);
            frame.text_shadowed(c.x - w * 0.5, y, font, Color::hex(0xff3b2f), state);
        }
        y += 16.0 * k;
        if self.settings.show_speed {
            let speed = format!("{:.1} m/s", self.player.horizontal_speed());
            let w = Frame::text_width(&speed, font);
            frame.text_shadowed(c.x - w * 0.5, y, font, Color::WHITE.with_alpha(0.75), &speed);
        }

        // Capacités (en bas au centre)
        let size = 64.0 * k;
        let gap = 14.0 * k;
        let by = screen.y - size - 28.0 * k;
        let input = ctx.input();
        let boxes = [
            ("Dash", bind_label(input, self.settings.bind(Action::Dash))),
            ("Flash", bind_label(input, self.settings.bind(Action::Flash))),
        ];
        let total = boxes.len() as f32 * size + (boxes.len() - 1) as f32 * gap;
        for (i, (name, key)) in boxes.iter().enumerate() {
            let x = c.x - total * 0.5 + i as f32 * (size + gap);
            frame.ui_rect(x, by, size, size, Color::hex(0x0c0809).with_alpha(0.8));
            let ready_fraction = if i == 0 {
                (self.dash_charges / DASH_CHARGES).min(1.0)
            } else {
                1.0 - (self.flash_cooldown / self.flash_cooldown_max()).clamp(0.0, 1.0)
            };
            let ready = if i == 0 { self.dash_charges >= 1.0 } else { self.flash_cooldown <= 0.0 };
            let accent = if i == 0 { Color::hex(0xff3b2f) } else { Color::hex(0xffb03b) };
            // Remplissage = recharge
            let fill_h = size * ready_fraction;
            frame.ui_rect(x, by + size - fill_h, size, fill_h, accent.with_alpha(if ready { 0.35 } else { 0.15 }));
            // Bordure
            let t = (2.0 * k).round().max(1.0);
            let border = if ready { accent } else { Color::hex(0x3a1c1c) };
            frame.ui_rect(x, by, size, t, border);
            frame.ui_rect(x, by + size - t, size, t, border);
            frame.ui_rect(x, by, t, size, border);
            frame.ui_rect(x + size - t, by, t, size, border);

            let name_w = Frame::text_width(name, font);
            frame.text_shadowed(x + (size - name_w) * 0.5, by + 10.0 * k, font, Color::WHITE, name);
            let key_w = Frame::text_width(key, font);
            frame.text_shadowed(x + (size - key_w) * 0.5, by + size - 22.0 * k, font, Color::WHITE.with_alpha(0.7), key);

            if i == 0 {
                // Charges de dash
                let pip_w = (size - 20.0 * k) / DASH_CHARGES;
                for p in 0..DASH_CHARGES as usize {
                    let filled = self.dash_charges >= p as f32 + 1.0;
                    let px = x + 10.0 * k + p as f32 * pip_w;
                    let color = if filled { accent } else { Color::hex(0x3a1c1c) };
                    frame.ui_rect(px + 2.0 * k, by + size * 0.5 - 2.0 * k, pip_w - 4.0 * k, 4.0 * k, color);
                }
            } else if !ready {
                let secs = format!("{:.1}", self.flash_cooldown);
                let w = Frame::text_width(&secs, font);
                frame.text_shadowed(x + (size - w) * 0.5, by + size * 0.5 - 6.0 * k, font, Color::WHITE, &secs);
            }
        }

        // Sauts en l'air restants (petits losanges à gauche des capacités)
        let jx = c.x - total * 0.5 - 26.0 * k;
        for j in 0..self.player.settings.air_jumps {
            let filled = j < self.player.air_jumps_left() || self.player.is_grounded();
            let color = if filled { Color::WHITE.with_alpha(0.85) } else { Color::WHITE.with_alpha(0.2) };
            frame.ui_rect_centered(jx, by + size - 10.0 * k - j as f32 * 14.0 * k, 10.0 * k, 10.0 * k, color);
        }

        if self.screen_flash > 0.0 {
            frame.ui_rect(0.0, 0.0, screen.x, screen.y, Color::hex(0xffd29a).with_alpha(self.screen_flash * 2.0));
        }
        if self.death_flash > 0.0 {
            frame.ui_rect(0.0, 0.0, screen.x, screen.y, Color::hex(0x6a0000).with_alpha(self.death_flash * 1.5));
        }
        if self.hurt_flash > 0.0 {
            frame.vignette((self.hurt_flash * 2.5).min(0.9), Color::hex(0x8a0000));
        }
    }

    /// Vie, vague, ennemis restants, score (mode Horde).
    fn draw_horde_hud(&self, frame: &mut Frame, k: f32, font: f32) {
        let screen = frame.screen_size();
        let cx = screen.x * 0.5;
        let bone = Color::hex(0xe8dcc4);
        let blood = Color::hex(0xd8261a);

        // Vague
        let big = (4.0 * k).round();
        let (title, sub) = if self.horde.countdown > 0.0 {
            (format!("Vague {} dans {:.0}", self.horde.wave + 1, self.horde.countdown.ceil()), "Prepare-toi".to_string())
        } else {
            (format!("Vague {}", self.horde.wave), format!("{} ennemis restants", self.horde.remaining()))
        };
        let w = Frame::text_width(&title, big);
        frame.ui_rect(cx - w * 0.5 - 14.0 * k, 8.0 * k, w + 28.0 * k, 40.0 * k, Color::hex(0x0c0809).with_alpha(0.7));
        frame.text_shadowed(cx - w * 0.5, 14.0 * k, big, blood, &title);
        let w = Frame::text_width(&sub, font);
        frame.text_shadowed(cx - w * 0.5, 56.0 * k, font, bone, &sub);

        // Score et record (à droite)
        let lines = [
            format!("Score {}   Tues {}", self.horde.score, self.horde.kills),
            format!("Record : vague {}  ({} pts)", self.horde_records.best_wave, self.horde_records.best_score),
        ];
        for (i, line) in lines.iter().enumerate() {
            let w = Frame::text_width(line, font);
            frame.text_shadowed(screen.x - w - 14.0 * k, (12.0 + i as f32 * 16.0) * k, font, Color::WHITE, line);
        }

        // Barre de vie (en bas à gauche)
        let (bw, bh) = (280.0 * k, 20.0 * k);
        let (x, y) = (24.0 * k, screen.y - 48.0 * k);
        let frac = (self.health / MAX_HEALTH).clamp(0.0, 1.0);
        frame.ui_rect(x - 3.0 * k, y - 3.0 * k, bw + 6.0 * k, bh + 6.0 * k, Color::hex(0x0c0809).with_alpha(0.8));
        frame.ui_rect(x, y, bw, bh, Color::hex(0x2a0c0c));
        let low = frac < 0.3;
        let pulse = if low { 0.75 + 0.25 * (self.heartbeat * 6.0).sin() } else { 1.0 };
        frame.ui_gradient(x, y, bw * frac, bh, [
            Color::hex(0xff3b2f).scale(pulse),
            Color::hex(0xff3b2f).scale(pulse),
            Color::hex(0x8a1410).scale(pulse),
            Color::hex(0x8a1410).scale(pulse),
        ]);
        let hp = format!("{:.0}", self.health.ceil());
        frame.text_shadowed(x + 8.0 * k, y + (bh - Frame::text_height(font)) * 0.5, font, Color::WHITE, &hp);
        frame.text_shadowed(x, y - 20.0 * k, font, bone, "Vie");

        // Bannière de vague (grande, au centre, qui s'efface)
        if let Some((text, t)) = &self.banner {
            let a = (2.5 - t).clamp(0.0, 1.0);
            let size = (6.0 * k).round();
            let w = Frame::text_width(text, size);
            frame.text_shadowed(cx - w * 0.5, screen.y * 0.3, size, blood.with_alpha(a), text);
        }
        // Points du dernier ennemi abattu, près du réticule
        if let Some((pts, t)) = self.kill_popup {
            let text = format!("+{pts}");
            let w = Frame::text_width(&text, font);
            let y = screen.y * 0.5 - 30.0 * k - t * 30.0 * k;
            frame.text_shadowed(cx - w * 0.5, y, font, Color::hex(0xffc94a).with_alpha(1.0 - t / 0.9), &text);
        }

        // Vie basse : bords rouges qui battent
        if low && self.horde_over.is_none() {
            let a = 0.35 + 0.25 * (self.heartbeat * 6.0).sin();
            frame.vignette(a, Color::hex(0x6a0000));
        }
    }

    /// Chrono, cibles restantes, record, splits et astuces du défi.
    fn draw_speedrun_hud(&self, ctx: &Context, frame: &mut Frame, k: f32, font: f32) {
        let screen = frame.screen_size();
        let cx = screen.x * 0.5;
        let gold = Color::hex(0xffc94a);
        let bone = Color::hex(0xe8dcc4);

        // Chrono
        let big = (4.0 * k).round();
        let time = format_time(self.run.time);
        let color = if self.run.finished { gold } else if self.run.running { Color::WHITE } else { bone.with_alpha(0.6) };
        let w = Frame::text_width(&time, big);
        frame.ui_rect(cx - w * 0.5 - 14.0 * k, 8.0 * k, w + 28.0 * k, 40.0 * k, Color::hex(0x0c0809).with_alpha(0.7));
        frame.text_shadowed(cx - w * 0.5, 14.0 * k, big, color, &time);

        // Cibles + record (à droite)
        let done = self.run.splits.len();
        let total = self.targets.len();
        let line1 = format!("Cibles {done}/{total}   Morts {}", self.run.deaths);
        let line2 = match self.records.best() {
            Some(b) => format!("Record {}", format_time(b)),
            None => "Pas encore de record".to_string(),
        };
        let mut lines = vec![(line1, Color::WHITE), (line2, Color::WHITE)];
        if let Mode::Station(i) = self.mode {
            // Médaille encore possible avec le temps en cours
            let (medal, at) = match STATIONS[i].medal(self.run.time) {
                Some(m) => (m, STATIONS[i].medals[m as usize]),
                None => (Medal::Bronze, STATIONS[i].medals[0]),
            };
            let late = self.run.time > at;
            let text = if late { "Aucune medaille".to_string() } else { format!("{} : {}", medal.name(), format_time(at)) };
            lines.push((text, if late { bone.with_alpha(0.6) } else { medal.color() }));
        }
        for (i, (line, color)) in lines.iter().enumerate() {
            let w = Frame::text_width(line, font);
            frame.text_shadowed(screen.x - w - 14.0 * k, (12.0 + i as f32 * 16.0) * k, font, *color, line);
        }
        if self.locked {
            let msg = "Checkpoint verrouille : il reste une cible. Laisse-toi tomber pour y retourner.";
            let w = Frame::text_width(msg, font);
            let y = screen.y * 0.62;
            frame.ui_rect(cx - w * 0.5 - 12.0 * k, y - 8.0 * k, w + 24.0 * k, 30.0 * k, Color::hex(0x3a0808).with_alpha(0.85));
            frame.text_shadowed(cx - w * 0.5, y, font, gold, msg);
        }

        // Dernier split
        if let Some(p) = &self.run.popup {
            if p.shown < 3.0 {
                let alpha = (3.0 - p.shown).min(1.0);
                let (delta_text, delta_color) = match p.delta {
                    _ if p.gold => (p.delta.map_or("meilleur segment".into(), format_delta), gold),
                    Some(d) if d <= 0.0 => (format_delta(d), Color::hex(0x5dff7a)),
                    Some(d) => (format_delta(d), Color::hex(0xff5d5d)),
                    None => (String::new(), Color::WHITE),
                };
                let text = format!("Cible {}  {}", p.index + 1, format_time(p.time));
                let full = format!("{text}   {delta_text}");
                let w = Frame::text_width(&full, font);
                let x = cx - w * 0.5;
                let y = 56.0 * k;
                frame.text_shadowed(x, y, font, Color::WHITE.with_alpha(alpha), &text);
                let tw = Frame::text_width(&format!("{text}   "), font);
                frame.text_shadowed(x + tw, y, font, delta_color.with_alpha(alpha), &delta_text);
            }
        }
        if !self.run.running && !self.run.finished {
            let msg = "Le chrono demarre au premier mouvement";
            let w = Frame::text_width(msg, font);
            frame.text_shadowed(cx - w * 0.5, 56.0 * k, font, bone.with_alpha(0.8), msg);
        }

        // Astuce de la zone
        if self.settings.show_hints {
            if let Some(hint) = self.current_hint(ctx.input()) {
                let w = Frame::text_width(&hint, font);
                let y = screen.y - 140.0 * k;
                frame.ui_rect(cx - w * 0.5 - 12.0 * k, y - 8.0 * k, w + 24.0 * k, 30.0 * k, Color::hex(0x0c0809).with_alpha(0.75));
                frame.text_shadowed(cx - w * 0.5, y, font, bone, &hint);
            }
        }
    }
}

impl Game for FpsGame {
    fn init(ctx: &mut Context) -> Self {
        let mut settings = Settings::load();
        if std::env::var_os("FASTFPS_SCREENSHOT").is_some() {
            settings.fullscreen = false; // captures de test en fenêtre (non sauvegardé)
        }
        // Essais : `FASTFPS_SET="shadows=0;msaa=1"` remplace des réglages sans les enregistrer.
        for pair in std::env::var("FASTFPS_SET").unwrap_or_default().split(';') {
            if let Some((key, value)) = pair.split_once('=') {
                settings.set(key.trim(), value.trim());
            }
        }
        if std::env::var_os("FASTFPS_BENCH").is_some() {
            (settings.vsync, settings.fps_limit) = (false, 0);
        }
        apply_settings(ctx, &mut settings);

        let mut world = CollisionWorld::new();
        let level = level::build(ctx, &mut world);

        // Collision des cibles : une simple sphère (le visuel est un œil).
        let target_data = MeshData::icosphere(0.6, 1, Color::WHITE);
        let (weapon, eye) = (assets::load(ModelId::Weapon), assets::load(ModelId::Eye));
        let (ghoul, brute) = (assets::load(ModelId::Ghoul), assets::load(ModelId::Brute));
        let (watcher, problems) = Watcher::new();
        let meshes = Meshes {
            cube: ctx.create_mesh(&MeshData::cuboid(Vec3::ONE, Color::WHITE)),
            eye_body: ctx.create_mesh(&eye.body),
            eye_iris: ctx.create_mesh(&eye.glow),
            gun: ctx.create_mesh(&weapon.body),
            gun_runes: ctx.create_mesh(&weapon.glow),
            gauntlet: ctx.create_mesh(&assets::load(ModelId::Gauntlet).body),
            flash: ctx.create_mesh(&MeshData::icosphere(1.0, 0, Color::WHITE)),
        };

        let targets = make_targets(&level);
        let (plate, slab) = models::trap_blocks();
        let (blade, blade_edge) = models::saw_blade();

        let mut player = CharacterController::new(level.spawn);
        player.settings.sprint_speed = SPRINT_SPEED;

        let auto_screenshot = std::env::var("FASTFPS_SCREENSHOT")
            .ok()
            .map(|p| (p, std::env::var("FASTFPS_VIEW").unwrap_or_else(|_| "game".into())));
        let mut menu = Menu::new();
        if let Some((_, view)) = &auto_screenshot {
            match view.split_once(':') {
                Some(("settings", tab)) => menu.open_settings(tab.parse().unwrap_or(0)),
                _ if view.as_str() == "menu" => {}
                _ => {
                    menu.screen = Screen::Hidden;
                    menu.started = true;
                }
            }
        }

        let kit = Kit::new(Some(ctx));
        let sfx = Sfx::load();
        // Ambiance de l'éclipse, en boucle pendant toute la partie
        ctx.audio().play(
            &sfx.ambience,
            PlayParams { volume: 0.55, bus: Bus::Ambience, looping: true, ..Default::default() },
        );
        let mut game = Self {
            mode: Mode::Arena,
            stash: Vec::new(),
            kit,
            editor: None,
            testing: false,
            custom_map: None,
            station_records: STATIONS.iter().map(|s| s.records()).collect(),
            records: Records::default(),
            run: Run::default(),
            results: None,
            ghost: Ghost::default(),
            ghost_run: Ghost::default(),
            locked: false,
            section_deaths: 0,
            traps: TrapState::new(&level.traps),
            trap_meshes: TrapMeshes {
                plate: ctx.create_mesh(&plate),
                slab: ctx.create_mesh(&slab),
                blade: ctx.create_mesh(&models::dress(blade, models::STEEL)),
                blade_edge: ctx.create_mesh(&models::dress(blade_edge, models::SMOOTH)),
                specter: ctx.create_mesh(&models::dress(models::specter(), models::SMOOTH)),
            },
            death_flash: 0.0,
            world,
            meshes,
            target_data,
            camera: Camera { position: player.eye_position(), ..Camera::default() },
            player,
            level,
            scene_changed: true,
            targets,
            tracers: Vec::new(),
            particles: Vec::new(),
            embers: Vec::new(),
            rng: Rng::new(42),
            settings,
            menu,
            jump_buffer: 0.0,
            fire_cooldown: 0.0,
            dash_charges: DASH_CHARGES,
            flash_cooldown: 0.0,
            recoil: 0.0,
            muzzle_flash: 0.0,
            hit_marker: 0.0,
            bob_phase: 0.0,
            fov_kick: 0.0,
            roll: 0.0,
            land_dip: 0.0,
            screen_flash: 0.0,
            score: 0,
            shots: 0,
            hits: 0,
            debug: false,
            sfx,
            sound_queue: Vec::new(),
            step_distance: 0.0,
            horde: Horde::new(7),
            horde_records: HordeRecords::load(),
            horde_over: None,
            health: MAX_HEALTH,
            hurt_flash: 0.0,
            shake: 0.0,
            heartbeat: 0.0,
            beat_timer: 0.0,
            banner: None,
            kill_popup: None,
            menu_was_open: true,
            horde_meshes: HordeMeshes {
                ghoul: ctx.create_mesh(&ghoul.body),
                ghoul_eyes: ctx.create_mesh(&ghoul.glow),
                brute: ctx.create_mesh(&brute.body),
                brute_eyes: ctx.create_mesh(&brute.glow),
                soul: ctx.create_mesh(&assets::load(ModelId::Soul).body),
            },
            muzzle: assets::muzzle(&weapon),
            watcher,
            toasts: problems.into_iter().map(|p| (p, TOAST_TIME)).collect(),
            auto_screenshot,
            screenshot_taken: false,
            bench: std::env::var_os("FASTFPS_BENCH").map(|_| Vec::new()),
        };
        for i in 0..game.targets.len() {
            game.spawn_target(i);
        }

        // Tests : FASTFPS_VIEW=challenge[@x,z,yaw,pitch] | records | results
        let view = game.auto_screenshot.as_ref().map(|(_, v)| v.clone()).unwrap_or_default();
        if view.starts_with("challenge") {
            game.start(ctx, Mode::Station(0));
        }
        if view == "records" {
            game.menu.screen = Screen::Records;
            game.menu.started = false;
        }
        if view == "results" {
            game.start(ctx, Mode::Station(0));
            game.run.deaths = 2;
            game.results = Some(game.results_for(83.42, Some(0), Some(91.1)));
        }
        if view == "stations" {
            game.menu.screen = Screen::Stations;
        }
        // station:N            → départ de la station N (0..=5)
        // station:N:C[,yaw,pitch[,recul,hauteur[,morts,fantôme]]] → vue depuis le checkpoint C
        if let Some(rest) = view.strip_prefix("station:") {
            let (n, at) = rest.split_once(':').unwrap_or((rest, ""));
            let n = n.parse().unwrap_or(0usize).min(STATIONS.len() - 1);
            game.start(ctx, Mode::Station(n));
            let v: Vec<f32> = at.split(',').filter_map(|v| v.parse().ok()).collect();
            if let Some((at, _)) = v.first().and_then(|c| game.level.checkpoints.get(*c as usize)) {
                let get = |i: usize| v.get(i).copied().unwrap_or(0.0);
                game.camera.yaw = get(1).to_radians();
                game.camera.pitch = get(2).to_radians();
                game.player.teleport(*at - game.camera.flat_forward() * get(3) + Vec3::Y * get(4));
                game.run.checkpoint = v[0] as usize;
                game.section_deaths = get(5) as u32;
                if get(6) > 0.0 {
                    // Faux fantôme arrêté devant le joueur
                    let at = game.player.position + game.camera.flat_forward() * get(6);
                    game.ghost = Ghost { points: vec![at; 600] };
                    game.run.running = true;
                }
                for i in 0..(v[0] as usize).min(game.targets.len()) {
                    if let Some(id) = game.targets[i].collider.take() {
                        game.world.remove(id);
                    }
                    game.targets[i].respawn_in = f32::INFINITY;
                }
            }
        }
        if view == "maps" {
            game.menu.open_maps();
        }
        if view == "credits" {
            game.menu.screen = Screen::Credits;
        }
        if view == "settings_sound" {
            game.menu.open_settings(5);
        }
        if let Some(rest) = view.strip_prefix("horde") {
            // horde      → vague 1 lancée tout de suite
            // horde:over → écran de fin de partie
            game.start(ctx, Mode::Horde);
            game.horde.countdown = 0.05;
            if rest == ":show" {
                // Un exemplaire de chaque démon face à la caméra
                game.horde.countdown = 1000.0;
                let base = game.player.position;
                game.horde.spawn_now(EnemyKind::Ghoul, base + vec3(-3.0, 0.1, -9.0));
                game.horde.spawn_now(EnemyKind::Brute, base + vec3(2.5, 0.1, -12.0));
                game.horde.spawn_now(EnemyKind::Eye, base + vec3(0.0, 4.0, -14.0));
            }
            if rest == ":over" {
                game.horde_over = Some(HordeOver {
                    wave: 7,
                    kills: 64,
                    score: 18_400,
                    record: true,
                    best: HordeRecords { best_wave: 7, best_score: 18_400, best_kills: 64 },
                });
            }
        }
        if let Some(rest) = view.strip_prefix("editor") {
            // editor            → nouvelle carte
            // editor:demo       → carte de démonstration construite par code
            // editor:demo:panel → idem, panneau d'outils ouvert
            // test:demo         → la carte de démonstration en jeu
            let mut map = MapData::new("Demo");
            if rest.starts_with(":demo") {
                map = custom::demo_map();
            }
            let mut editor = Editor::new(map, &game.kit);
            editor.panel = rest.ends_with(":panel");
            editor.capture_mode = true;
            game.editor = Some(editor);
            game.menu.screen = Screen::Hidden;
        }
        if view == "test:demo" {
            game.start_custom(custom::demo_map(), false);
        }
        if let Some(spec) = view.strip_prefix("game@").or_else(|| view.strip_prefix("challenge@")) {
            let n: Vec<f32> = spec.split(',').filter_map(|v| v.parse().ok()).collect();
            if n.len() >= 3 {
                let ray = Ray::new(vec3(n[0], 500.0, n[1]), Vec3::NEG_Y);
                let y = game.world.raycast(&ray, 1000.0).map_or(0.0, |h| h.point.y);
                game.player.teleport(vec3(n[0], y + 0.05, n[1]));
                game.camera.yaw = n[2].to_radians();
                game.camera.pitch = n.get(3).copied().unwrap_or(0.0).to_radians();
            }
        }
        game
    }

    fn update(&mut self, ctx: &mut Context) {
        let dt = ctx.time().delta();

        // Capture automatique (tests du rendu sans jouer).
        if let Some((path, _)) = &self.auto_screenshot {
            let t = ctx.time().elapsed();
            if let Some(samples) = &mut self.bench {
                if t > 2.0 && !self.screenshot_taken {
                    samples.push((dt * 1000.0, ctx.render_stats().cpu_ms));
                } else if self.screenshot_taken && !samples.is_empty() {
                    let _ = std::fs::write(format!("{path}.txt"), bench_report(samples, &ctx.render_stats()));
                    samples.clear();
                }
            }
            let at: f32 = std::env::var("FASTFPS_SHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(2.5);
            if t >= at && !self.screenshot_taken {
                ctx.screenshot(path.clone());
                self.screenshot_taken = true;
            } else if self.screenshot_taken {
                ctx.quit();
            }
        }

        if ctx.input().key_pressed(KeyCode::F11) {
            self.settings.fullscreen = !self.settings.fullscreen;
            ctx.set_fullscreen(self.settings.fullscreen);
            self.settings.save();
        }
        if ctx.input().key_pressed(KeyCode::F3) {
            self.debug = !self.debug;
        }

        // Volumes (son coupé si la fenêtre n'a pas le focus, selon le réglage)
        let s = &self.settings;
        let focused = ctx.input().window_focused();
        let master = if s.mute_unfocused && !focused { 0.0 } else { s.vol_master };
        let (fx, amb, ui) = (s.vol_effects, s.vol_ambience, s.vol_ui);
        ctx.audio().set_volumes(master, fx, amb, ui);

        self.watch_models(ctx, dt);

        // Effets qui s'estompent même en pause
        self.screen_flash = (self.screen_flash - dt).max(0.0);
        self.death_flash = (self.death_flash - dt).max(0.0);
        self.hurt_flash = (self.hurt_flash - dt).max(0.0);
        self.shake = (self.shake - dt * 1.5).max(0.0);
        self.heartbeat += dt;
        if let Some((_, t)) = &mut self.banner {
            *t += dt;
        }
        if self.banner.as_ref().is_some_and(|(_, t)| *t > 2.5) {
            self.banner = None;
        }
        if let Some((_, t)) = &mut self.kill_popup {
            *t += dt;
        }
        if self.kill_popup.is_some_and(|(_, t)| t > 0.9) {
            self.kill_popup = None;
        }
        if let Some(p) = &mut self.run.popup {
            p.shown += dt;
        }

        // Éditeur de cartes
        if self.editing() {
            let action = match &mut self.editor {
                Some(editor) => editor.update(ctx, &self.settings, &self.kit),
                None => EditorAction::None,
            };
            self.editor_sounds();
            self.handle_editor_action(ctx, action);
            ctx.set_status("Editeur");
            return;
        }

        // Fin de partie (Horde) : la partie est figée.
        if self.horde_over.is_some() {
            if ctx.cursor_grabbed() {
                ctx.set_cursor_grab(false);
            }
            if self.settings.pressed(ctx.input(), Action::Restart) {
                self.restart(ctx);
                ctx.set_cursor_grab(true);
            } else if ctx.input().key_pressed(KeyCode::Escape) {
                self.horde_over = None;
                self.menu.open();
            }
            ctx.set_status("Partie terminee");
            return;
        }

        // Écran de fin de course : la partie est figée.
        if self.results.is_some() {
            if ctx.cursor_grabbed() {
                ctx.set_cursor_grab(false);
            }
            if self.settings.pressed(ctx.input(), Action::Restart) {
                self.restart(ctx);
                ctx.set_cursor_grab(true);
            } else if ctx.input().key_pressed(KeyCode::Escape) {
                self.close_results();
            }
            ctx.set_status("Course terminee");
            return;
        }

        if self.menu.is_open() {
            if ctx.cursor_grabbed() {
                ctx.set_cursor_grab(false);
            }
            ctx.set_status("Menu");
            return; // le menu est géré dans render() (il a besoin de la Frame)
        }

        // Souris libérée (Échap, perte de focus) → pause, ou retour à l'éditeur pendant un test.
        if ctx.input().key_pressed(KeyCode::Escape) || (!ctx.cursor_grabbed() && self.auto_screenshot.is_none()) {
            if self.testing {
                self.back_to_editor(ctx);
            } else {
                ctx.set_cursor_grab(false);
                self.menu.open();
            }
            return;
        }

        // Recommencer instantanément
        if (self.mode.timed() || self.mode == Mode::Horde) && self.settings.pressed(ctx.input(), Action::Restart) {
            self.restart(ctx);
            return;
        }

        let input = ctx.input();
        if self.mode.timed() && !self.run.finished {
            let any = [Action::Dash, Action::Flash, Action::Fire, Action::Jump]
                .iter()
                .any(|a| self.settings.pressed(input, *a));
            if any {
                self.run.running = true;
            }
        }
        let d = input.mouse_delta() * self.settings.radians_per_count();
        let pitch_sign = if self.settings.invert_y { 1.0 } else { -1.0 };
        self.camera.rotate(d.x, d.y * pitch_sign);

        if self.settings.pressed(input, Action::Jump) {
            self.jump_buffer = JUMP_BUFFER;
        }
        if self.settings.pressed(input, Action::Dash) {
            self.try_dash(input);
        }
        if self.settings.pressed(input, Action::Flash) {
            self.try_flash(input);
        }

        // Tir automatique
        self.fire_cooldown -= dt;
        if self.settings.down(input, Action::Fire) && self.fire_cooldown <= 0.0 {
            self.fire();
            self.fire_cooldown = FIRE_INTERVAL;
        }

        // Recharges
        self.dash_charges = (self.dash_charges + dt / DASH_RECHARGE).min(DASH_CHARGES);
        self.flash_cooldown = (self.flash_cooldown - dt).max(0.0);

        // Effets visuels
        self.recoil = (self.recoil - dt * 7.0).max(0.0);
        self.muzzle_flash -= dt;
        self.hit_marker -= dt;
        self.fov_kick = (self.fov_kick - dt * 40.0).max(0.0);
        self.land_dip = (self.land_dip - dt * 1.2).max(0.0);
        if self.player.is_grounded() {
            self.bob_phase = (self.bob_phase + self.player.horizontal_speed() * dt * 1.7) % TAU;
        }
        for p in &mut self.particles {
            p.velocity.y -= p.gravity * dt;
            p.position += p.velocity * dt;
            p.life -= dt;
        }
        self.particles.retain(|p| p.life > 0.0);
        for t in &mut self.tracers {
            t.life -= dt;
        }
        self.tracers.retain(|t| t.life > 0.0);

        if self.mode.timed() {
            ctx.set_status(format_time(self.run.time));
        } else {
            let accuracy = if self.shots > 0 { self.hits * 100 / self.shots } else { 0 };
            ctx.set_status(format!("Score {} | Precision {}%", self.score, accuracy));
        }
    }

    fn fixed_update(&mut self, ctx: &mut Context) {
        if self.menu.is_open() || self.results.is_some() || self.horde_over.is_some() || self.editing() {
            return; // jeu en pause
        }
        let dt = ctx.time().fixed_delta();
        let input = ctx.input();

        let (wish, forward) = self.wish(input);

        // Chrono du défi : démarre au premier mouvement, compté à pas fixe (donc
        // indépendant des FPS et figé pendant la pause).
        if self.mode.timed() && !self.run.finished {
            if wish != Vec3::ZERO || self.jump_buffer > 0.0 {
                self.run.running = true;
            }
            if self.run.running {
                self.run.time += dt;
            }
        }
        let move_input = MoveInput {
            wish_dir: wish,
            sprint: self.settings.down(input, Action::Sprint) && forward > 0.0,
            jump: self.jump_buffer > 0.0
                || (self.settings.down(input, Action::Jump) && self.player.is_grounded()),
            crouch: self.settings.down(input, Action::Crouch),
        };
        self.level.traps.place_movers(&mut self.world, self.traps.clock + dt);
        let (ev, trap) = self.traps.step(&self.level, &mut self.world, &mut self.player, move_input, dt);
        if self.run.running {
            self.ghost_run.record(self.run.time, self.player.position);
        }
        if ev.any_jump() {
            self.jump_buffer = 0.0;
        }
        self.jump_buffer -= dt;
        if ev.landed && ev.land_speed > 8.0 {
            self.land_dip = ((ev.land_speed - 8.0) * 0.012).min(0.18);
        }
        if ev.slide_started {
            self.fov_kick = self.fov_kick.max(5.0);
        }
        if ev.wall_jumped || ev.air_jumped {
            let at = self.player.position;
            self.burst(at, Vec3::NEG_Y, 6, Color::WHITE.with_alpha(0.8), 2.5, 4.0);
        }
        self.movement_sounds(&ev, dt);

        // Mécanismes : tremplins, âmes, dalles
        if trap.launched {
            self.fov_kick = 10.0;
            let s = self.sfx.force[2].clone();
            self.sound(s, 0.55, 0.7);
            let s = self.sfx.any(|s| &s.thruster);
            self.sound(s, 0.35, 0.8);
        }
        if let Some(at) = trap.soul {
            self.dash_charges = DASH_CHARGES;
            self.flash_cooldown = 0.0;
            self.fov_kick = self.fov_kick.max(6.0);
            self.burst(at, Vec3::Y, 22, SOUL_COLOR, 5.0, -1.0);
            let s = self.sfx.glass.clone();
            let p = self.sfx.vary(1.2);
            self.sound(s, 0.6, p);
        }
        if trap.cracked {
            let at = self.player.position;
            self.burst(at, Vec3::NEG_Y, 8, Color::hex(0x8a7a6a), 3.0, 16.0);
            let s = self.sfx.any(|s| &s.impact);
            self.sound(s, 0.5, 0.55);
        }

        // Checkpoints : le dernier touché devient le point de réapparition
        let feet = self.player.position;
        let mut reached = false;
        self.locked = false;
        for (i, (cp, _)) in self.level.checkpoints.iter().enumerate() {
            let close = Vec3::new(feet.x - cp.x, 0.0, feet.z - cp.z).length() < 3.0 && (feet.y - cp.y).abs() < 2.5;
            // Une cible oubliée ? Le checkpoint reste éteint : tomber ramène à la section.
            let needed = self.level.gates.get(i).map_or(0, |n| *n);
            if close && self.targets.iter().take(needed).any(|t| t.collider.is_some()) {
                self.locked = true;
            } else if close && i != self.run.checkpoint {
                self.run.checkpoint = i;
                self.section_deaths = 0;
                self.screen_flash = self.screen_flash.max(0.06);
                reached = i > 0;
            }
        }
        if reached {
            let s = self.sfx.bong.clone();
            self.sound_ui(s, 0.55);
        }

        // Chute dans le vide, contact avec la lave ou une lame
        if trap.killed {
            let respawn = if self.mode.timed() {
                self.level.checkpoints.get(self.run.checkpoint).map_or(self.level.spawn, |c| c.0)
            } else {
                self.level.spawn
            };
            self.player.teleport(respawn);
            self.dash_charges = DASH_CHARGES;
            self.flash_cooldown = 0.0;
            self.traps.respawn();
            if self.mode.timed() {
                self.run.deaths += 1;
                self.section_deaths += 1;
                if self.section_deaths == GUIDE_AFTER && self.guide().is_some() {
                    self.toasts.push(("Des lueurs montrent le chemin.".to_string(), TOAST_TIME));
                }
                self.death_flash = 0.35;
            }
            let s = self.sfx.boom[1].clone();
            self.sound(s, 0.5, 0.6);
            if self.mode == Mode::Horde {
                self.hurt_player(25.0, respawn, Vec3::ZERO); // tomber coûte cher
            }
        }

        if self.mode == Mode::Horde {
            self.update_horde(dt);
        }

        // Cibles : elles flottent (collider déplacé) et réapparaissent après un délai.
        let t = ctx.time().elapsed();
        let bob = self.level.target_bob;
        for i in 0..self.targets.len() {
            let target = &mut self.targets[i];
            match target.collider {
                Some(id) => {
                    target.position = target.home + Vec3::Y * (t * 1.6 + target.phase).sin() * bob;
                    self.world.set_transform(id, Mat4::from_translation(target.position));
                }
                None => {
                    target.respawn_in -= dt;
                    if target.respawn_in <= 0.0 {
                        self.spawn_target(i);
                    }
                }
            }
        }
    }

    fn render(&mut self, ctx: &mut Context, frame: &mut Frame) {
        self.render_frame(ctx, frame);
        self.draw_toasts(frame);
    }
}

impl FpsGame {
    /// Recharge les modèles réexportés depuis Blender.
    fn watch_models(&mut self, ctx: &mut Context, dt: f32) {
        for (_, left) in &mut self.toasts {
            *left -= dt;
        }
        self.toasts.retain(|(_, left)| *left > 0.0);
        for change in self.watcher.update(dt) {
            let text = match change {
                Change::Message(text) => text,
                Change::Reload(id, model, text) => {
                    self.show_model(ctx, id, &model);
                    text
                }
            };
            self.toasts.push((text, TOAST_TIME));
        }
    }

    fn show_model(&mut self, ctx: &mut Context, id: ModelId, model: &Model) {
        let (m, h) = (&self.meshes, &self.horde_meshes);
        let (body, glow) = match id {
            ModelId::Weapon => (m.gun, Some(m.gun_runes)),
            ModelId::Gauntlet => (m.gauntlet, None),
            ModelId::Eye => (m.eye_body, Some(m.eye_iris)),
            ModelId::Ghoul => (h.ghoul, Some(h.ghoul_eyes)),
            ModelId::Brute => (h.brute, Some(h.brute_eyes)),
            ModelId::Soul => (h.soul, None),
            _ => return, // décor : au prochain lancement
        };
        ctx.update_mesh(body, &model.body);
        if let Some(glow) = glow {
            ctx.update_mesh(glow, &model.glow);
        }
        if id == ModelId::Weapon {
            self.muzzle = assets::muzzle(model);
        }
    }

    /// Messages sur les modèles, en bas à gauche, par-dessus tout le reste.
    fn draw_toasts(&self, frame: &mut Frame) {
        let screen = frame.screen_size();
        let k = (screen.y / 720.0).max(0.75);
        let font = (2.0 * k).round().max(1.0);
        for (i, (text, _)) in self.toasts.iter().rev().take(4).enumerate() {
            let y = screen.y - (110.0 + i as f32 * 32.0) * k;
            let w = Frame::text_width(text, font);
            frame.ui_rect(14.0 * k, y - 7.0 * k, w + 20.0 * k, 28.0 * k, Color::hex(0x0c0809).with_alpha(0.85));
            frame.text_shadowed(24.0 * k, y, font, Color::hex(0xe8dcc0), text);
        }
    }

    fn render_frame(&mut self, ctx: &mut Context, frame: &mut Frame) {
        let dt = ctx.time().delta();
        self.flush_sounds(ctx);
        let s = &self.settings;

        // --- Caméra ---
        let t0 = ctx.time().elapsed();
        let shake = vec3((t0 * 53.0).sin(), (t0 * 67.0).sin(), (t0 * 59.0).sin()) * self.shake * 0.12;
        self.camera.position = self.player.interpolated_eye(ctx.time().alpha()) - Vec3::Y * self.land_dip + shake;
        let screen = frame.screen_size();
        let aspect = screen.x / screen.y.max(1.0);
        let mut hfov = s.fov;
        if s.dynamic_fov {
            let sprint = ((self.player.horizontal_speed() - self.player.settings.walk_speed) / 4.0).clamp(0.0, 1.0);
            hfov += sprint * 6.0 + self.fov_kick;
        }
        // Le réglage est un FOV horizontal (comme la plupart des FPS) : on le convertit.
        let target_fov_y = 2.0 * ((hfov.to_radians() * 0.5).tan() / aspect).atan();
        self.camera.fov_y += (target_fov_y - self.camera.fov_y) * (dt * 12.0).min(1.0);

        let target_roll = match self.player.wall_run_normal() {
            Some(n) if s.camera_tilt => self.camera.right().dot(-n).signum() * 9f32.to_radians(),
            _ => 0.0,
        };
        self.roll += (target_roll - self.roll) * (dt * 8.0).min(1.0);
        self.camera.roll = self.roll;

        let (_, far, fog) = VIEW_DISTANCES[s.view_distance.min(VIEW_DISTANCES.len() - 1)];
        self.camera.far = far;
        let mood = if self.editing() { Mood::Lava } else { self.level.mood };
        frame.environment = mood.environment();
        frame.environment.fog_density *= fog / 0.007;
        frame.camera = self.camera;
        let t = ctx.time().elapsed();
        let (listen_pos, listen_right) = (self.camera.position, self.camera.right());
        ctx.audio().set_listener(listen_pos, listen_right);

        // --- Éditeur ---
        if self.editing() {
            let mut action = EditorAction::None;
            let fov_y = 2.0 * ((self.settings.fov.to_radians() * 0.5).tan() / aspect).atan();
            if let Some(editor) = &mut self.editor {
                editor.camera.fov_y = fov_y;
                editor.camera.far = far;
                ctx.audio().set_listener(editor.camera.position, editor.camera.right());
                let eyes = EyeMeshes { body: self.meshes.eye_body, iris: self.meshes.eye_iris };
                editor.render(frame, &self.kit, &eyes, t);
                frame.vignette(0.45, Color::hex(0x0e0204));
                if editor.panel {
                    action = editor.draw_panel(ctx.input(), frame, &self.kit);
                } else {
                    editor.draw_hud(frame);
                }
            }
            self.editor_sounds();
            self.handle_editor_action(ctx, action);
            return;
        }
        let s = &self.settings;

        // --- Monde ---
        if std::mem::take(&mut self.scene_changed) {
            ctx.set_static_scene(self.level.props.iter().map(|p| StaticProp {
                mesh: p.mesh,
                transform: p.transform,
                tint: p.tint,
                emissive: p.emissive,
                detail: p.detail as u8,
            }));
        }
        frame.draw_static_scene(s.detail as u8);

        // Braseros : flammes qui vacillent + lumière
        for (i, &pos) in self.level.braziers.iter().enumerate() {
            let k = i as f32 * 1.7;
            let f = 0.85 + 0.15 * (t * 13.0 + k).sin() * (t * 7.3 + k * 2.0).sin();
            let m = Mat4::from_scale_rotation_translation(vec3(1.0, f * 1.2, 1.0), Quat::from_rotation_y(t * 2.0 + k), pos);
            frame.draw_emissive(self.level.flame_mesh, m, Color::WHITE, 1.0);
            frame.point_light(pos + Vec3::Y * 0.7, Color::hex(0xff6a2a), 2.4 * f, 12.0);
        }
        // Checkpoints du défi : le brasero s'allume quand on l'atteint
        for (i, &(_, pos)) in self.level.checkpoints.iter().enumerate() {
            if self.mode.timed() && i <= self.run.checkpoint {
                let k = i as f32 * 2.3;
                let f = 0.85 + 0.15 * (t * 13.0 + k).sin() * (t * 7.3 + k * 2.0).sin();
                let m = Mat4::from_scale_rotation_translation(vec3(1.0, f * 1.2, 1.0), Quat::from_rotation_y(t * 2.0 + k), pos);
                frame.draw_emissive(self.level.flame_mesh, m, Color::WHITE, 1.0);
                frame.point_light(pos + Vec3::Y * 0.7, Color::hex(0xff6a2a), 2.6 * f, 13.0);
            } else {
                frame.point_light(pos + Vec3::Y * 0.3, Color::hex(0x8a1a10), 0.6, 4.0);
            }
        }
        // Lave
        for (i, &(pos, r)) in self.level.lava.iter().enumerate() {
            let f = 0.9 + 0.1 * (t * 1.5 + i as f32).sin();
            frame.point_light(pos + Vec3::Y * 0.5, Color::hex(0xff4a12), 2.2 * f, r * 4.0);
        }
        // Tremplins : runes qui pulsent
        for pad in &self.level.pads {
            let glow = 0.5 + 0.5 * (t * 4.0).sin();
            frame.draw_emissive(self.level.pad_glow, Mat4::from_translation(pad.position - Vec3::Y * 0.25), Color::hex(0xff3a1a), 0.6 + glow * 0.4);
            frame.point_light(pad.position + Vec3::Y * 0.6, Color::hex(0xff3a1a), 1.2 + glow, 7.0);
        }
        self.draw_traps(frame, ctx.time().alpha(), ctx.time().fixed_delta(), t);
        self.draw_ghost(frame, t);
        self.draw_guide(frame, t);
        // Cibles : des yeux qui fixent le joueur
        for target in self.targets.iter().filter(|t| t.collider.is_some()) {
            let to_cam = (self.camera.position - target.position).normalize_or_zero();
            let rot = Quat::from_rotation_arc(Vec3::Z, to_cam);
            let m = Mat4::from_rotation_translation(rot, target.position);
            frame.draw_emissive(self.meshes.eye_body, m, Color::WHITE, 0.05);
            frame.draw_emissive(self.meshes.eye_iris, m, target.color, 0.9);
            frame.point_light(target.position + to_cam * 0.8, target.color, 0.9, 5.0);
        }

        // Horde : démons, boules de feu, âmes
        if self.mode == Mode::Horde {
            self.draw_horde(frame, t);
        }

        // Braises qui flottent autour du joueur
        let wanted = EMBER_COUNTS[s.detail.min(EMBER_COUNTS.len() - 1)];
        let cam = self.camera.position;
        self.embers.truncate(wanted);
        while self.embers.len() < wanted {
            self.embers.push(Ember { position: cam, velocity: Vec3::ZERO, life: 0.0, phase: 0.0 });
        }
        for e in &mut self.embers {
            e.life -= dt;
            if e.life <= 0.0 || e.position.distance(cam) > 32.0 {
                let a = self.rng.range(0.0, TAU);
                let d = self.rng.range(1.0, 28.0);
                e.position = cam + vec3(a.cos() * d, self.rng.range(-3.0, 10.0), a.sin() * d);
                e.velocity = vec3(self.rng.range(-0.4, 0.4), self.rng.range(0.4, 1.3), self.rng.range(-0.4, 0.4));
                e.life = self.rng.range(4.0, 9.0);
                e.phase = self.rng.range(0.0, TAU);
            }
            let wobble = vec3((t * 1.3 + e.phase).sin(), 0.0, (t * 1.1 + e.phase).cos()) * 0.35;
            e.position += (e.velocity + wobble) * dt;
            let flicker = 0.6 + 0.4 * (t * 9.0 + e.phase * 3.0).sin();
            let size = 0.045 * flicker * (e.life / 2.0).min(1.0);
            frame.draw_emissive(
                self.meshes.cube,
                Mat4::from_scale_rotation_translation(Vec3::splat(size), Quat::from_rotation_y(e.phase + t), e.position),
                Color::hex(0xff7a2a),
                1.0,
            );
        }
        for p in &self.particles {
            let size = p.size * (p.life / p.max_life);
            frame.draw_emissive(
                self.meshes.cube,
                Mat4::from_scale_rotation_translation(Vec3::splat(size), Quat::from_rotation_y(p.life * 9.0), p.position),
                p.color,
                0.6,
            );
        }
        for tr in &self.tracers {
            frame.line(tr.from, tr.to, Color::hex(0xff8a4a).with_alpha(tr.life / TRACER_LIFE));
        }

        // --- Arme (canon à main + gantelet) ---
        let vm = self.view_model_matrix();
        if self.muzzle_flash > 0.0 {
            frame.point_light(vm.transform_point3(self.muzzle), Color::hex(0xff7a2a), 4.0, 9.0);
        }
        if s.show_weapon && !self.menu.is_open() {
            frame.draw_viewmodel(self.meshes.gun, vm, Color::WHITE, 0.0);
            frame.draw_viewmodel(self.meshes.gauntlet, vm, Color::WHITE, 0.0);
            let pulse = 0.65 + 0.35 * (t * 2.5).sin() + self.recoil * 0.3;
            frame.draw_viewmodel(self.meshes.gun_runes, vm, Color::WHITE, pulse.min(1.0));
            if self.muzzle_flash > 0.0 {
                let m = vm * Mat4::from_scale_rotation_translation(Vec3::splat(0.07), Quat::from_rotation_z(t * 40.0), self.muzzle);
                frame.draw_viewmodel(self.meshes.flash, m, Color::hex(0xff7a2a), 1.0);
            }
        }

        // --- Debug ---
        if self.debug {
            self.world.debug_draw(frame, self.player.position, 6.0, Color::hex(0x00ff88).with_alpha(0.6));
            self.player.debug_draw(frame, Color::hex(0xff3366));
        }

        // --- Interface ---
        // Sons d'ouverture / fermeture du menu et clics
        let open = self.menu.is_open();
        if open != self.menu_was_open {
            let s = if open { self.sfx.ui_open.clone() } else { self.sfx.ui_close.clone() };
            self.sound_ui(s, 0.5);
            self.menu_was_open = open;
        }
        if self.menu.take_clicks() > 0 {
            let s = self.sfx.ui_click.clone();
            self.sound_ui(s, 0.55);
        }

        if let Some(over) = self.horde_over {
            self.draw_hud(ctx, frame);
            let restart_key = bind_label(ctx.input(), self.settings.bind(Action::Restart));
            let (restart, to_menu) = self.menu.draw_horde_over(
                ctx.input(),
                frame,
                over.wave,
                over.kills,
                over.score,
                over.record,
                (over.best.best_wave, over.best.best_score),
                &restart_key,
            );
            if restart {
                self.restart(ctx);
                ctx.set_cursor_grab(true);
            } else if to_menu {
                self.horde_over = None;
                self.menu.open();
            }
            return;
        }
        if let Some(results) = self.results {
            self.draw_hud(ctx, frame);
            let restart_key = bind_label(ctx.input(), self.settings.bind(Action::Restart));
            match self.menu.draw_results(ctx.input(), frame, &results, &self.records, &restart_key) {
                Some(ResultChoice::Restart) => {
                    self.restart(ctx);
                    ctx.set_cursor_grab(true);
                }
                Some(ResultChoice::Next) => {
                    if let Mode::Station(i) = self.mode {
                        self.start(ctx, Mode::Station((i + 1).min(STATIONS.len() - 1)));
                        ctx.set_cursor_grab(true);
                    }
                }
                Some(ResultChoice::Menu) => {
                    self.close_results();
                    if self.testing {
                        self.back_to_editor(ctx);
                    }
                }
                None => {}
            }
            return;
        }
        if !self.menu.is_open() {
            self.draw_hud(ctx, frame);
            if self.testing {
                let screen = frame.screen_size();
                let k = (screen.y / 720.0).max(0.75);
                let font = (2.0 * k).round().max(1.0);
                let msg = "TEST - Echap : retour a l'editeur";
                frame.text_shadowed(14.0 * k, 30.0 * k, font, Color::hex(0x5dff7a), msg);
            }
            return;
        }
        let info = MenuInfo {
            perf: PerfInfo {
                fps: ctx.time().fps(),
                frame_ms: if ctx.time().fps() > 0.0 { 1000.0 / ctx.time().fps() } else { 0.0 },
                stats: ctx.render_stats(),
                msaa_options: ctx.supported_msaa(),
            },
            records: &self.station_records,
            station: if let Mode::Station(i) = self.mode { Some(i) } else { None },
            in_horde: self.mode == Mode::Horde,
            horde_best: (self.horde_records.best_wave, self.horde_records.best_score, self.horde_records.best_kills),
        };
        let result = self.menu.draw(ctx.input(), frame, &mut self.settings, &info);
        if result.changed {
            apply_settings(ctx, &mut self.settings);
        }
        if result.start_horde {
            self.start(ctx, Mode::Horde);
            ctx.set_cursor_grab(true);
        }
        if result.resume {
            self.menu.screen = Screen::Hidden;
            self.menu.started = true;
            ctx.set_cursor_grab(true);
        }
        let wanted = if result.start_arena { Some(Mode::Arena) } else { result.start_station.map(Mode::Station) };
        if let Some(mode) = wanted {
            self.start(ctx, mode);
            ctx.set_cursor_grab(true);
        }
        if let Some(file) = result.play_map {
            if let Some(map) = MapData::load(&file) {
                self.start_custom(map, false);
                ctx.set_cursor_grab(true);
            }
        }
        if let Some(file) = result.edit_map {
            self.open_editor(file);
            ctx.set_cursor_grab(true);
        }
        if result.quit {
            ctx.quit();
        }
    }
}

/// Résumé d'une mesure `FASTFPS_BENCH`.
fn bench_report(samples: &mut [(f32, f32)], s: &RenderStats) -> String {
    let n = samples.len().max(1) as f32;
    let cpu = samples.iter().map(|x| x.1).sum::<f32>() / n;
    let frame = samples.iter().map(|x| x.0).sum::<f32>() / n;
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let p99 = samples.get(samples.len() * 99 / 100).map_or(0.0, |x| x.0);
    format!(
        "{:.0} FPS | image {frame:.2} ms (99e centile {p99:.2}) | CPU {cpu:.2} ms | {} appels | {} instances | {} triangles\n",
        1000.0 / frame, s.draw_calls, s.instances, s.triangles
    )
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,wgpu_hal=error,fastfps_engine=info"))
        .init();
    // Options : `--ecran N` (1 = principal) et `--exporter-modeles [dossier]` (pour Blender).
    let mut monitor = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--ecran" => monitor = args.next().and_then(|n| n.parse().ok()),
            "--exporter-modeles" => {
                let dir = args.next().unwrap_or_else(|| "modeles-origine".into());
                match assets::export_builtin(dir.as_ref()) {
                    Ok(n) => println!("{n} modeles ecrits dans {dir}"),
                    Err(e) => {
                        eprintln!("Export impossible dans {dir} : {e}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            other => log::warn!("Option inconnue : {other}"),
        }
    }
    // Les tests de capture restent en fenêtre ; sinon on respecte le réglage (plein écran par défaut).
    let fullscreen = std::env::var_os("FASTFPS_SCREENSHOT").is_none() && Settings::load().fullscreen;
    let config = EngineConfig {
        title: "FastFPS".into(),
        screenshot_dir: Some(data_dir().join("captures")),
        fullscreen,
        monitor,
        focused: std::env::var_os("FASTFPS_SCREENSHOT").is_none(), // une capture ne vole pas le clavier
        ..Default::default()
    };
    if let Err(e) = fastfps_engine::app::run::<FpsGame>(config) {
        // Sans console (release Windows, app macOS), on laisse une trace dans un fichier.
        let report = data_dir().join("erreur.txt");
        let _ = std::fs::write(&report, format!("FastFPS n'a pas pu démarrer :\n{e}\n"));
        eprintln!("Erreur : {e} (détails dans {})", report.display());
        std::process::exit(1);
    }
}

/// Dossier des réglages et captures du joueur.
pub fn data_dir() -> std::path::PathBuf {
    fastfps_engine::paths::data_dir("FastFPS")
}
