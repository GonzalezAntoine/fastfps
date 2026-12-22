//! Menu principal / pause et écran des paramètres.

use fastfps_engine::prelude::*;
use fastfps_engine::ui::Theme;

use crate::settings::{
    bind_label, is_bindable, is_bindable_button, Action, Bind, Settings, CROSSHAIR_COLORS,
    DETAIL_LEVELS, FPS_LIMITS, PRESETS, SHADOW_LEVELS, VIEW_DISTANCES,
};
use crate::custom::{self, MapInfo};
use crate::campaign::STATIONS;
use crate::speedrun::{format_date, format_time, Medal, Records, Results};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// En jeu : pas de menu.
    Hidden,
    Main,
    Settings,
    Stations,
    Records,
    Maps,
    Credits,
}

/// Choix de l'écran de fin de course.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultChoice {
    Restart,
    Next,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Controls,
    Keys,
    Graphics,
    Performance,
    Sound,
}

const TABS: [(Tab, &str); 5] = [
    (Tab::Controls, "Souris"),
    (Tab::Keys, "Touches"),
    (Tab::Graphics, "Graphismes"),
    (Tab::Performance, "Performances"),
    (Tab::Sound, "Son"),
];

#[derive(Default)]
pub struct MenuResult {
    pub resume: bool,
    pub quit: bool,
    /// Un réglage a changé : il faut l'appliquer.
    pub changed: bool,
    pub start_arena: bool,
    pub start_station: Option<usize>,
    pub start_horde: bool,
    /// Jouer cette carte perso (nom de fichier).
    pub play_map: Option<String>,
    /// Ouvrir l'éditeur : `Some(None)` = nouvelle carte.
    pub edit_map: Option<Option<String>>,
}

/// Ce que le menu doit savoir de la partie.
pub struct MenuInfo<'a> {
    pub perf: PerfInfo,
    /// Records de chaque station.
    pub records: &'a [Records],
    /// Station en cours.
    pub station: Option<usize>,
    pub in_horde: bool,
    /// Records de la Horde : (vague, score, ennemis tués).
    pub horde_best: (u32, u32, u32),
}

pub struct Menu {
    pub screen: Screen,
    tab: Tab,
    ui: UiState,
    capturing: Option<Action>,
    capture_armed: bool,
    maps: Vec<MapInfo>,
    confirm_delete: Option<String>,
    /// Station affichée par l'écran des records.
    records_of: usize,
    /// La partie a commencé (« Reprendre » au lieu de « Jouer »).
    pub started: bool,
}

/// Infos affichées dans l'onglet Performances.
pub struct PerfInfo {
    pub fps: f32,
    pub frame_ms: f32,
    pub stats: RenderStats,
    pub msaa_options: Vec<u32>,
}

impl Menu {
    pub fn new() -> Self {
        Self {
            screen: Screen::Main,
            tab: Tab::Controls,
            ui: UiState::default(),
            capturing: None,
            capture_armed: false,
            maps: Vec::new(),
            confirm_delete: None,
            records_of: 0,
            started: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.screen != Screen::Hidden
    }

    pub fn open(&mut self) {
        self.screen = Screen::Main;
        self.capturing = None;
    }

    /// Clics sur des boutons depuis le dernier appel (pour le son).
    pub fn take_clicks(&mut self) -> u32 {
        self.ui.take_clicks()
    }

    /// Ouvre l'écran « Mes cartes ».
    pub fn open_maps(&mut self) {
        self.maps = custom::list();
        self.confirm_delete = None;
        self.screen = Screen::Maps;
    }

    /// Ouvre directement un onglet des paramètres (0..=3).
    pub fn open_settings(&mut self, tab: usize) {
        self.screen = Screen::Settings;
        self.tab = TABS[tab.min(TABS.len() - 1)].0;
    }

    /// Gestion de la touche Échap quand le menu est ouvert.
    fn back(&mut self, settings: &Settings, result: &mut MenuResult) {
        if self.capturing.take().is_some() {
            return;
        }
        match self.screen {
            Screen::Settings => {
                settings.save();
                self.screen = Screen::Main;
            }
            Screen::Stations | Screen::Records | Screen::Maps | Screen::Credits => self.screen = Screen::Main,
            Screen::Main if self.started => result.resume = true,
            _ => {}
        }
    }

    /// Écran de fin de course.
    pub fn draw_results(
        &mut self,
        input: &Input,
        frame: &mut Frame,
        results: &Results,
        records: &Records,
        restart_label: &str,
    ) -> Option<ResultChoice> {
        let mut ui = Ui::new(&mut self.ui, input, frame);
        ui.theme = theme();
        let screen = ui.screen();
        ui.rect(Rect::new(0.0, 0.0, screen.x, screen.y), Color::hex(0x0a0204).with_alpha(0.6));
        let panel = Rect::centered(screen * 0.5, ui.px(680.0), ui.px(580.0));
        ui.panel(panel);
        let pad = ui.px(28.0);
        let inner = Rect::new(panel.x + pad, panel.y + pad, panel.w - 2.0 * pad, panel.h - 2.0 * pad);

        let mut y = inner.y;
        let line = |y: f32, h: f32| Rect::new(inner.x, y, inner.w, h);
        ui.label(line(y, ui.px(30.0)), "Parcours termine", ui.font(4.0), ui.theme.text, Align::Center);
        y += ui.px(54.0);
        let time_color = if results.is_record() { Color::hex(0xffc94a) } else { ui.theme.text };
        ui.label(line(y, ui.px(50.0)), &format_time(results.time), ui.font(8.0), time_color, Align::Center);
        y += ui.px(76.0);

        let verdict = match results.rank {
            Some(0) => "NOUVEAU RECORD !".to_string(),
            Some(r) => format!("{}e meilleur temps", r + 1),
            None => "Hors du top 10".to_string(),
        };
        let verdict_color = if results.is_record() { Color::hex(0xffc94a) } else { ui.theme.accent };
        ui.label(line(y, ui.px(24.0)), &verdict, ui.font(3.0), verdict_color, Align::Center);
        y += ui.px(40.0);

        let mut info = format!("Morts : {}", results.deaths);
        if let Some(prev) = results.previous_best {
            let diff = results.time - prev;
            let sign = if diff < 0.0 { "-" } else { "+" };
            info.push_str(&format!("    Ancien record : {} ({sign}{:.2})", format_time(prev), diff.abs()));
        }
        ui.label(line(y, ui.px(20.0)), &info, ui.font(2.0), ui.theme.text_dim, Align::Center);
        y += ui.px(36.0);

        // Médaille
        if results.medal.is_some() || results.next_medal.is_some() {
            let (text, color) = match results.medal {
                Some(m) => (format!("Medaille : {}", m.name()), m.color()),
                None => ("Pas encore de medaille".to_string(), ui.theme.text_dim),
            };
            ui.label(line(y, ui.px(24.0)), &text, ui.font(3.0), color, Align::Center);
            y += ui.px(30.0);
            if let Some((m, t)) = results.next_medal {
                let text = format!("Prochaine : {} en {}", m.name(), format_time(t));
                ui.label(line(y, ui.px(20.0)), &text, ui.font(2.0), ui.theme.text_dim, Align::Center);
            }
            y += ui.px(32.0);
        }

        // Top 5
        let size = ui.font(2.0);
        for (i, run) in records.runs.iter().take(5).enumerate() {
            let this = results.rank == Some(i);
            let color = if this { ui.theme.accent } else { ui.theme.text };
            let text = format!("{}.  {}   {} mort(s)   {}", i + 1, format_time(run.time), run.deaths, format_date(run.date));
            ui.label(line(y, ui.px(22.0)), &text, size, color, Align::Center);
            y += ui.px(24.0);
        }

        let mut choices = vec![(ResultChoice::Restart, format!("Recommencer ({restart_label})"))];
        if results.has_next {
            choices.push((ResultChoice::Next, "Station suivante".to_string()));
        }
        choices.push((ResultChoice::Menu, "Menu".to_string()));
        let n = choices.len() as f32;
        let bw = (inner.w - ui.px(12.0) * (n - 1.0)) / n;
        let by = inner.y + inner.h - ui.px(46.0);
        let mut picked = None;
        for (i, (choice, text)) in choices.iter().enumerate() {
            let x = inner.x + i as f32 * (bw + ui.px(12.0));
            if ui.button(Rect::new(x, by, bw, ui.px(46.0)), text) {
                picked = Some(*choice);
            }
        }
        picked
    }

    /// Écran de fin de partie de la Horde. Renvoie (recommencer, retour au menu).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_horde_over(
        &mut self,
        input: &Input,
        frame: &mut Frame,
        wave: u32,
        kills: u32,
        score: u32,
        record: bool,
        best: (u32, u32),
        restart_label: &str,
    ) -> (bool, bool) {
        let mut ui = Ui::new(&mut self.ui, input, frame);
        ui.theme = theme();
        let screen = ui.screen();
        ui.rect(Rect::new(0.0, 0.0, screen.x, screen.y), Color::hex(0x200000).with_alpha(0.65));
        let panel = Rect::centered(screen * 0.5, ui.px(600.0), ui.px(440.0));
        ui.panel(panel);
        let pad = ui.px(28.0);
        let inner = Rect::new(panel.x + pad, panel.y + pad, panel.w - 2.0 * pad, panel.h - 2.0 * pad);
        let line = |y: f32, h: f32| Rect::new(inner.x, y, inner.w, h);
        let mut y = inner.y;
        ui.label(line(y, ui.px(40.0)), "Tu es tombe", ui.font(6.0), ui.theme.accent, Align::Center);
        y += ui.px(70.0);
        ui.label(line(y, ui.px(30.0)), &format!("Vague {wave}"), ui.font(5.0), ui.theme.text, Align::Center);
        y += ui.px(56.0);
        let stats = format!("{kills} demons abattus    score {score}");
        ui.label(line(y, ui.px(22.0)), &stats, ui.font(2.0), ui.theme.text, Align::Center);
        y += ui.px(34.0);
        if record {
            ui.label(line(y, ui.px(24.0)), "NOUVEAU RECORD !", ui.font(3.0), Color::hex(0xffc94a), Align::Center);
        } else {
            let text = format!("Record : vague {}  ({} pts)", best.0, best.1);
            ui.label(line(y, ui.px(24.0)), &text, ui.font(2.0), ui.theme.text_dim, Align::Center);
        }
        let bw = (inner.w - ui.px(16.0)) * 0.5;
        let by = inner.y + inner.h - ui.px(46.0);
        let restart = ui.button(Rect::new(inner.x, by, bw, ui.px(46.0)), &format!("Recommencer ({restart_label})"));
        let menu = ui.button(Rect::new(inner.x + bw + ui.px(16.0), by, bw, ui.px(46.0)), "Menu principal");
        (restart, menu)
    }

    pub fn draw(&mut self, input: &Input, frame: &mut Frame, settings: &mut Settings, info: &MenuInfo) -> MenuResult {
        let perf = &info.perf;
        let mut result = MenuResult::default();

        // Assignation d'une touche en cours ?
        if let Some(action) = self.capturing {
            if self.capture_armed {
                if input.key_pressed(KeyCode::Escape) {
                    self.capturing = None;
                } else if let Some(k) = input.pressed_keys().find(|k| is_bindable(*k)) {
                    settings.set_bind(action, Bind::Key(k));
                    self.capturing = None;
                    result.changed = true;
                } else if let Some(b) = input.pressed_buttons().find(|b| is_bindable_button(*b)) {
                    settings.set_bind(action, Bind::Mouse(b));
                    self.capturing = None;
                    result.changed = true;
                }
            }
            self.capture_armed = true;
        } else if input.key_pressed(KeyCode::Escape) {
            self.back(settings, &mut result);
        }

        let mut ui = Ui::new(&mut self.ui, input, frame);
        ui.theme = theme();
        let screen = ui.screen();
        ui.rect(Rect::new(0.0, 0.0, screen.x, screen.y), Color::hex(0x0a0204).with_alpha(0.55));

        match self.screen {
            Screen::Hidden => {}
            Screen::Main => match draw_main(&mut ui, self.started, info, input, settings) {
                Some(MainChoice::Resume) => result.resume = true,
                Some(MainChoice::Stations) => self.screen = Screen::Stations,
                Some(MainChoice::Arena) => result.start_arena = true,
                Some(MainChoice::Horde) => result.start_horde = true,
                Some(MainChoice::Credits) => self.screen = Screen::Credits,
                Some(MainChoice::Records) => {
                    self.records_of = info.station.unwrap_or(self.records_of);
                    self.screen = Screen::Records;
                }
                Some(MainChoice::Maps) => {
                    self.maps = custom::list();
                    self.confirm_delete = None;
                    self.screen = Screen::Maps;
                }
                Some(MainChoice::Settings) => self.screen = Screen::Settings,
                Some(MainChoice::Quit) => {
                    settings.save();
                    result.quit = true;
                }
                None => {}
            },
            Screen::Stations => match draw_stations(&mut ui, info) {
                Some(Some(i)) => result.start_station = Some(i),
                Some(None) => self.screen = Screen::Main,
                None => {}
            },
            Screen::Maps => {
                let mut maps = std::mem::take(&mut self.maps);
                let mut confirm = self.confirm_delete.take();
                match draw_maps(&mut ui, &maps, &mut confirm) {
                    Some(MapChoice::Back) => self.screen = Screen::Main,
                    Some(MapChoice::New) => result.edit_map = Some(None),
                    Some(MapChoice::Play(f)) => result.play_map = Some(f),
                    Some(MapChoice::Edit(f)) => result.edit_map = Some(Some(f)),
                    Some(MapChoice::Delete(f)) => {
                        custom::delete(&f);
                        maps = custom::list();
                    }
                    None => {}
                }
                self.maps = maps;
                self.confirm_delete = confirm;
            }
            Screen::Credits => {
                if draw_credits(&mut ui) {
                    self.screen = Screen::Main;
                }
            }
            Screen::Records => {
                let mut of = self.records_of;
                let back = draw_records(&mut ui, info.records, &mut of, info.horde_best);
                self.records_of = of;
                if back {
                    self.screen = Screen::Main;
                }
            }
            Screen::Settings => {
                let mut tab = self.tab;
                let mut capturing = self.capturing;
                let back = draw_settings(&mut ui, &mut tab, &mut capturing, input, settings, perf, &mut result);
                self.tab = tab;
                if capturing != self.capturing {
                    self.capturing = capturing;
                    self.capture_armed = false;
                }
                if back {
                    settings.save();
                    self.screen = Screen::Main;
                }
            }
        }
        result
    }
}

enum MainChoice {
    Resume,
    Stations,
    Horde,
    Arena,
    Records,
    Maps,
    Settings,
    Credits,
    Quit,
}

fn draw_main(ui: &mut Ui, started: bool, info: &MenuInfo, input: &Input, settings: &Settings) -> Option<MainChoice> {
    let x = ui.px(90.0);
    let mut y = ui.px(70.0);
    let title = ui.font(9.0);
    ui.frame.text_shadowed(x, y, title, ui.theme.accent, "FastFPS");
    y += Frame::text_height(title) + ui.px(14.0);
    let sub = ui.font(2.0);
    ui.frame.text_shadowed(x + ui.px(4.0), y, sub, ui.theme.text, "Sous l'eclipse");
    y += ui.px(40.0);

    let (w, h, gap) = (ui.px(320.0), ui.px(40.0), ui.px(8.0));
    let mut buttons: Vec<(MainChoice, &str)> = Vec::new();
    if started {
        buttons.push((MainChoice::Resume, "Reprendre"));
    }
    buttons.push((MainChoice::Stations, "Les Stations (parcours)"));
    let horde_label = if started && info.in_horde { "Recommencer la Horde" } else { "Horde (survie)" };
    buttons.push((MainChoice::Horde, horde_label));
    buttons.push((MainChoice::Arena, "Arene libre"));
    buttons.push((MainChoice::Maps, "Mes cartes (editeur)"));
    buttons.push((MainChoice::Records, "Records"));
    buttons.push((MainChoice::Settings, "Parametres"));
    buttons.push((MainChoice::Credits, "Credits"));
    buttons.push((MainChoice::Quit, "Quitter"));
    let mut choice = None;
    for (c, label) in buttons {
        if ui.button(Rect::new(x, y, w, h), label) {
            choice = Some(c);
        }
        y += h + gap;
    }

    // Rappel des commandes.
    let l = |a: Action| bind_label(input, settings.bind(a));
    let help = format!(
        "{}{}{}{} : bouger    {} : sauter (x2 en l'air, wall jump)\n\
         {} : sprint    {} : glissade (en courant)\n\
         {} : dash    {} : flash    {} : tirer    {} : recommencer\n\
         Cours le long d'un mur pour faire un wall run.\n\
         Saute contre un rebord en avancant pour l'escalader.",
        l(Action::Forward),
        l(Action::Left),
        l(Action::Back),
        l(Action::Right),
        l(Action::Jump),
        l(Action::Sprint),
        l(Action::Crouch),
        l(Action::Dash),
        l(Action::Flash),
        l(Action::Fire),
        l(Action::Restart),
    );
    let size = ui.font(2.0);
    let lines = help.lines().count() as f32;
    let pad = ui.px(14.0);
    let box_w = Frame::text_width(&help, size) + 2.0 * pad;
    let box_h = lines * 9.0 * size + 2.0 * pad - 2.0 * size;
    // En bas à droite, pour ne pas chevaucher les boutons.
    let hx = (ui.screen().x - box_w - ui.px(40.0)).max(x + w + ui.px(30.0));
    let hy = ui.screen().y - box_h - ui.px(40.0);
    ui.panel(Rect::new(hx, hy, box_w, box_h));
    ui.text(hx + pad, hy + pad, size, ui.theme.text, &help);
    choice
}

/// Crédits. Renvoie `true` pour revenir au menu.
fn draw_credits(ui: &mut Ui) -> bool {
    let screen = ui.screen();
    let panel = Rect::centered(screen * 0.5, ui.px(760.0).min(screen.x - 20.0), ui.px(560.0).min(screen.y - 20.0));
    ui.panel(panel);
    let pad = ui.px(28.0);
    let title = ui.font(4.0);
    ui.text(panel.x + pad, panel.y + pad, title, ui.theme.text, "Credits");
    let size = ui.font(2.0);
    let lines: [(&str, &str); 6] = [
        ("FastFPS - Sous l'eclipse", "Jeu et moteur ecrits en Rust, tout est genere par code."),
        ("Bruitages", "Kenney.nl - packs Sci-fi, Interface et RPG (CC0)."),
        ("Ambiance sonore", "Generee par le jeu (drone, vent, grondements)."),
        ("Rendu et fenetre", "wgpu, winit, glam, gltf (licences MIT / Apache 2.0)."),
        ("Son", "cpal et lewton (licences Apache 2.0 / MIT)."),
        ("Police", "Police pixel 5x7 dessinee pour le jeu."),
    ];
    let mut y = panel.y + pad + Frame::text_height(title) + ui.px(30.0);
    for (head, body) in lines {
        ui.text(panel.x + pad, y, size, ui.theme.accent, head);
        y += ui.px(20.0);
        ui.text(panel.x + pad, y, size, ui.theme.text, body);
        y += ui.px(34.0);
    }
    let (bw, fh) = (ui.px(220.0), ui.px(46.0));
    ui.button(Rect::new(panel.x + panel.w - pad - bw, panel.y + panel.h - pad - fh, bw, fh), "Retour")
}

enum MapChoice {
    Back,
    New,
    Play(String),
    Edit(String),
    Delete(String),
}

/// Écran « Mes cartes » : jouer, éditer, supprimer, créer.
fn draw_maps(ui: &mut Ui, maps: &[MapInfo], confirm: &mut Option<String>) -> Option<MapChoice> {
    let screen = ui.screen();
    let panel = Rect::centered(screen * 0.5, ui.px(900.0).min(screen.x - 20.0), ui.px(620.0).min(screen.y - 20.0));
    ui.panel(panel);
    let pad = ui.px(24.0);
    let title = ui.font(4.0);
    ui.text(panel.x + pad, panel.y + pad, title, ui.theme.text, "Mes cartes");
    let mut choice = None;

    let (bw, bh) = (ui.px(240.0), ui.px(40.0));
    if ui.button(Rect::new(panel.x + panel.w - pad - bw, panel.y + pad - ui.px(6.0), bw, bh), "+ Nouvelle carte") {
        choice = Some(MapChoice::New);
    }

    let size = ui.font(2.0);
    let top = panel.y + pad + Frame::text_height(title) + ui.px(30.0);
    let row_h = ui.px(46.0);
    let max_rows = ((panel.h - (top - panel.y) - ui.px(80.0)) / row_h).floor().max(1.0) as usize;
    if maps.is_empty() {
        let msg = "Aucune carte. Cree ta premiere carte avec le bouton Nouvelle carte !";
        ui.text(panel.x + pad, top, size, ui.theme.text_dim, msg);
    }
    for (i, m) in maps.iter().take(max_rows).enumerate() {
        let y = top + i as f32 * row_h;
        let row = Rect::new(panel.x + pad, y, panel.w - 2.0 * pad, row_h - ui.px(8.0));
        ui.rect(row, ui.theme.widget);
        ui.text(row.x + ui.px(12.0), row.y + ui.px(6.0), size, ui.theme.text, &m.name);
        let info = format!("{} objets, {} cibles", m.objects, m.targets);
        ui.text(row.x + ui.px(12.0), row.y + ui.px(22.0), size, ui.theme.text_dim, &info);
        let b = ui.px(118.0);
        let g = ui.px(8.0);
        let del = Rect::new(row.x + row.w - b, row.y + ui.px(4.0), b, row.h - ui.px(8.0));
        let edit = Rect::new(del.x - g - b, del.y, b, del.h);
        let play = Rect::new(edit.x - g - b, del.y, b, del.h);
        if ui.button(play, "Jouer") {
            choice = Some(MapChoice::Play(m.file.clone()));
        }
        if ui.button(edit, "Editer") {
            choice = Some(MapChoice::Edit(m.file.clone()));
        }
        let confirming = confirm.as_deref() == Some(m.file.as_str());
        if ui.button(del, if confirming { "Confirmer ?" } else { "Supprimer" }) {
            if confirming {
                choice = Some(MapChoice::Delete(m.file.clone()));
                *confirm = None;
            } else {
                *confirm = Some(m.file.clone());
            }
        }
    }
    if maps.len() > max_rows {
        let more = format!("... et {} autres (les plus recentes sont en haut)", maps.len() - max_rows);
        ui.text(panel.x + pad, top + max_rows as f32 * row_h, size, ui.theme.text_dim, &more);
    }

    let fh = ui.px(46.0);
    if ui.button(Rect::new(panel.x + panel.w - pad - ui.px(220.0), panel.y + panel.h - pad - fh, ui.px(220.0), fh), "Retour") {
        choice = Some(MapChoice::Back);
    }
    choice
}

/// Choix d'une station : `Some(Some(i))` pour jouer, `Some(None)` pour revenir au menu.
fn draw_stations(ui: &mut Ui, info: &MenuInfo) -> Option<Option<usize>> {
    let screen = ui.screen();
    let panel = Rect::centered(screen * 0.5, ui.px(1060.0).min(screen.x - 20.0), ui.px(670.0).min(screen.y - 20.0));
    ui.panel(panel);
    let pad = ui.px(24.0);
    let title = ui.font(4.0);
    let size = ui.font(2.0);
    ui.text(panel.x + pad, panel.y + pad, title, ui.theme.text, "Les Stations");
    let earned: Vec<Option<Medal>> =
        STATIONS.iter().zip(info.records).map(|(s, r)| r.best().and_then(|t| s.medal(t))).collect();
    let count = |m: Medal| earned.iter().filter(|e| e.is_some_and(|e| e >= m)).count();
    let summary = format!("Eclipse {}/{n}   Or {}/{n}   Bronze {}/{n}", count(Medal::Eclipse), count(Medal::Gold), count(Medal::Bronze), n = STATIONS.len());
    let head = Rect::new(panel.x + pad, panel.y + pad, panel.w - 2.0 * pad, Frame::text_height(title));
    ui.label(head, &summary, size, Color::hex(0xffc94a), Align::Right);

    let mut choice = None;
    let top = panel.y + pad + Frame::text_height(title) + ui.px(20.0);
    let (row_h, gap) = (ui.px(76.0), ui.px(8.0));
    for (i, s) in STATIONS.iter().enumerate() {
        let r = Rect::new(panel.x + pad, top + i as f32 * (row_h + gap), panel.w - 2.0 * pad, row_h);
        let hot = ui.hovered(r);
        ui.rect(r, Color::hex(if hot { 0x2c1416 } else { 0x1a0c0e }).with_alpha(0.9));
        let edge = earned[i].map_or(ui.theme.border, Medal::color);
        ui.rect(Rect::new(r.x, r.y, ui.px(6.0), r.h), edge);

        let x = r.x + ui.px(22.0);
        ui.text(x, r.y + ui.px(12.0), ui.font(3.0), ui.theme.text, &format!("{}. {}", i + 1, s.name));
        // Difficulté : une goutte de sang par niveau
        for d in 0..6 {
            let on = d < s.difficulty;
            let c = if on { ui.theme.accent } else { Color::hex(0x3a2426) };
            ui.rect(Rect::new(x + ui.px(290.0 + d as f32 * 15.0), r.y + ui.px(16.0), ui.px(10.0), ui.px(14.0)), c);
        }
        ui.text(x, r.y + ui.px(48.0), size, ui.theme.text_dim, s.theme);

        // Record et prochaine médaille, à gauche du bouton
        let play = Rect::new(r.x + r.w - ui.px(150.0), r.y + ui.px(17.0), ui.px(136.0), ui.px(42.0));
        let info_r = Rect::new(play.x - ui.px(290.0), r.y + ui.px(10.0), ui.px(276.0), ui.px(20.0));
        let best = info.records.get(i).and_then(Records::best);
        let (text, color) = match (best, earned[i]) {
            (Some(t), Some(m)) => (format!("{}  {}", m.name(), format_time(t)), m.color()),
            (Some(t), None) => (format_time(t), ui.theme.text),
            _ => ("Jamais terminee".to_string(), ui.theme.text_dim),
        };
        ui.label(info_r, &text, size, color, Align::Right);
        if let Some((m, t)) = s.next_medal(earned[i]) {
            let low = Rect::new(info_r.x, r.y + ui.px(28.0), info_r.w, info_r.h);
            ui.label(low, &format!("{} : {}", m.name(), format_time(t)), size, ui.theme.text_dim, Align::Right);
        }
        let label = if info.station == Some(i) { "Rejouer" } else { "Jouer" };
        if ui.button(play, label) {
            choice = Some(Some(i));
        }
    }
    let (bw, fh) = (ui.px(220.0), ui.px(46.0));
    if ui.button(Rect::new(panel.x + panel.w - pad - bw, panel.y + panel.h - pad - fh, bw, fh), "Retour") {
        choice = Some(None);
    }
    choice
}

/// Écran des records. Renvoie `true` pour revenir au menu.
fn draw_records(ui: &mut Ui, all: &[Records], of: &mut usize, horde: (u32, u32, u32)) -> bool {

    let screen = ui.screen();
    let panel = Rect::centered(screen * 0.5, ui.px(900.0).min(screen.x - 20.0), ui.px(620.0).min(screen.y - 20.0));
    ui.panel(panel);
    let pad = ui.px(24.0);
    let title = ui.font(4.0);
    ui.text(panel.x + pad, panel.y + pad, title, ui.theme.text, "Records");
    let names: Vec<&str> = STATIONS.iter().map(|s| s.name).collect();
    let pick = Rect::new(panel.x + panel.w - pad - ui.px(380.0), panel.y + pad - ui.px(4.0), ui.px(380.0), ui.px(38.0));
    ui.choice(pick, &names, of);
    let records = &all[(*of).min(all.len() - 1)];
    let size = ui.font(2.0);
    let line_h = ui.px(24.0);
    let top = panel.y + pad + Frame::text_height(title) + ui.px(26.0);
    let col_w = (panel.w - 3.0 * pad) * 0.5;

    // Colonne gauche : top 10
    let lx = panel.x + pad;
    ui.text(lx, top, size, ui.theme.accent, "Meilleurs temps");
    if records.runs.is_empty() {
        ui.text(lx, top + line_h * 1.5, size, ui.theme.text_dim, "Aucune course terminee.");
    }
    for (i, run) in records.runs.iter().enumerate() {
        let y = top + line_h * (i as f32 + 1.5);
        let color = if i == 0 { Color::hex(0xffc94a) } else { ui.theme.text };
        ui.text(lx, y, size, color, &format!("{:>2}. {}", i + 1, format_time(run.time)));
        let extra = format!("{} mort(s)  {}", run.deaths, format_date(run.date));
        ui.label(Rect::new(lx, y, col_w, Frame::text_height(size)), &extra, size, ui.theme.text_dim, Align::Right);
    }

    // Colonne droite : splits du record et meilleurs segments
    let rx = panel.x + 2.0 * pad + col_w;
    ui.text(rx, top, size, ui.theme.accent, "Record : temps par cible");
    if records.pb_splits.is_empty() {
        ui.text(rx, top + line_h * 1.5, size, ui.theme.text_dim, "Termine le parcours !");
    }
    for (i, split) in records.pb_splits.iter().enumerate() {
        let y = top + line_h * (i as f32 + 1.5);
        ui.text(rx, y, size, ui.theme.text, &format!("Cible {}", i + 1));
        let gold = records.gold.get(i).map_or(String::new(), |g| format!("min {:.2}", g));
        ui.text(rx + ui.px(110.0), y, size, ui.theme.text, &format_time(*split));
        ui.label(Rect::new(rx, y, col_w, Frame::text_height(size)), &gold, size, ui.theme.text_dim, Align::Right);
    }
    if let Some(sob) = records.sum_of_best(records.pb_splits.len()) {
        let y = top + line_h * (records.pb_splits.len() as f32 + 2.5);
        ui.text(rx, y, size, Color::hex(0xffc94a), &format!("Temps ideal : {}", format_time(sob)));
    }

    // Records de la Horde (en bas)
    let hy = panel.y + panel.h - pad - ui.px(46.0) - ui.px(40.0);
    let sep = ui.px(1.0).max(1.0);
    ui.rect(Rect::new(panel.x + pad, hy - ui.px(12.0), panel.w - 2.0 * pad, sep), ui.theme.border);
    let horde_text = if horde.0 == 0 {
        "Horde : pas encore de partie.".to_string()
    } else {
        format!("Horde : vague {}   score {}   {} demons abattus", horde.0, horde.1, horde.2)
    };
    ui.text(panel.x + pad, hy, size, ui.theme.accent, &horde_text);

    let bw = ui.px(220.0);
    let fh = ui.px(46.0);
    ui.button(Rect::new(panel.x + panel.w - pad - bw, panel.y + panel.h - pad - fh, bw, fh), "Retour")
}

/// Découpe une ligne de réglage en (libellé, widget).
fn row(content: Rect, i: usize, row_h: f32, gap: f32, widget_w: f32) -> (Rect, Rect) {
    let y = content.y + i as f32 * (row_h + gap);
    let r = Rect::new(content.x, y, content.w, row_h);
    (r.left(content.w - widget_w), r.right(widget_w))
}

fn draw_settings(
    ui: &mut Ui,
    tab: &mut Tab,
    capturing: &mut Option<Action>,
    input: &Input,
    s: &mut Settings,
    perf: &PerfInfo,
    result: &mut MenuResult,
) -> bool {
    let screen = ui.screen();
    let w = ui.px(900.0).min(screen.x - ui.px(20.0));
    let h = ui.px(660.0).min(screen.y - ui.px(20.0));
    let panel = Rect::centered(screen * 0.5, w, h);
    ui.panel(panel);

    let pad = ui.px(24.0);
    let title = ui.font(4.0);
    ui.text(panel.x + pad, panel.y + pad, title, ui.theme.text, "Parametres");

    // Onglets
    let tabs_y = panel.y + pad + Frame::text_height(title) + ui.px(18.0);
    let tab_w = (panel.w - 2.0 * pad) / TABS.len() as f32;
    let tab_h = ui.px(40.0);
    for (i, (t, name)) in TABS.iter().enumerate() {
        let r = Rect::new(panel.x + pad + i as f32 * tab_w, tabs_y, tab_w, tab_h);
        if ui.tab(r, name, *tab == *t) {
            *tab = *t;
            *capturing = None;
        }
    }
    let sep = ui.px(1.0).max(1.0);
    ui.rect(Rect::new(panel.x + pad, tabs_y + tab_h, panel.w - 2.0 * pad, sep), ui.theme.border);

    let footer_h = ui.px(46.0);
    let content = Rect::new(
        panel.x + pad,
        tabs_y + tab_h + ui.px(18.0),
        panel.w - 2.0 * pad,
        panel.h - (tabs_y - panel.y) - tab_h - ui.px(18.0) - footer_h - 2.0 * pad,
    );
    let (row_h, gap, widget_w) = (ui.px(34.0), ui.px(6.0), ui.px(360.0));
    let label_size = ui.font(2.0);
    let row = |i: usize| row(content, i, row_h, gap, widget_w);
    let mut changed = false;

    macro_rules! label {
        ($r:expr, $t:expr) => {
            ui.label($r, $t, label_size, ui.theme.text, Align::Left)
        };
    }

    match *tab {
        Tab::Controls => {
            let (l, r) = row(0);
            label!(l, "Sensibilite de la souris");
            let text = format!("{:.2}", s.sensitivity);
            changed |= ui.slider(1, r, &mut s.sensitivity, 0.05, 5.0, 0.05, &text);
            let (l, r) = row(1);
            label!(l, "Inverser l'axe vertical");
            changed |= ui.toggle(r, &mut s.invert_y);
            let (l, r) = row(2);
            label!(l, "Taille du reticule");
            let text = format!("{:.1}", s.crosshair_size);
            changed |= ui.slider(2, r, &mut s.crosshair_size, 0.5, 3.0, 0.1, &text);
            let (l, r) = row(3);
            label!(l, "Couleur du reticule");
            let names: Vec<&str> = CROSSHAIR_COLORS.iter().map(|(n, _)| *n).collect();
            changed |= ui.choice(r, &names, &mut s.crosshair_color);

            // Aperçu du réticule
            let (l, _) = row(5);
            let c = Vec2::new(content.x + content.w - widget_w * 0.5, l.center().y + ui.px(20.0));
            ui.rect(Rect::centered(c, ui.px(140.0), ui.px(90.0)), Color::hex(0x5e140e));
            draw_crosshair(ui.frame, c, s, 0.0, false);
            label!(Rect::new(l.x, l.y, l.w, row_h * 2.0), "Apercu");
        }
        Tab::Keys => {
            // 11 actions : lignes un peu plus serrées
            let (kh, kg) = (row_h * 0.88, gap * 0.5);
            for (i, a) in Action::ALL.iter().enumerate() {
                let (l, r) = self::row(content, i, kh, kg, widget_w);
                label!(l, a.label());
                let text = if *capturing == Some(*a) {
                    "Appuie sur une touche...".to_string()
                } else {
                    bind_label(input, s.bind(*a))
                };
                if ui.button(r, &text) {
                    *capturing = Some(*a);
                }
                if *capturing == Some(*a) {
                    let t = ui.px(2.0).max(1.0);
                    ui.border(r, t, ui.theme.accent);
                }
            }
        }
        Tab::Graphics => {
            let (l, r) = row(0);
            label!(l, "Champ de vision");
            let text = format!("{:.0}°", s.fov);
            changed |= ui.slider(3, r, &mut s.fov, 60.0, 120.0, 1.0, &text);
            let (l, r) = row(1);
            label!(l, "Anti-aliasing (MSAA)");
            let names: Vec<String> =
                perf.msaa_options.iter().map(|n| if *n <= 1 { "Desactive".into() } else { format!("{n}x") }).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut idx = perf.msaa_options.iter().position(|n| *n == s.msaa).unwrap_or(0);
            if ui.choice(r, &refs, &mut idx) {
                s.msaa = perf.msaa_options[idx];
                changed = true;
            }
            let (l, r) = row(2);
            label!(l, "Distance d'affichage");
            let names: Vec<&str> = VIEW_DISTANCES.iter().map(|(n, _, _)| *n).collect();
            changed |= ui.choice(r, &names, &mut s.view_distance);
            let (l, r) = row(3);
            label!(l, "Details du decor");
            changed |= ui.choice(r, &DETAIL_LEVELS, &mut s.detail);
            let (l, r) = row(4);
            label!(l, "Plein ecran");
            changed |= ui.toggle(r, &mut s.fullscreen);
            let (l, r) = row(5);
            label!(l, "Afficher l'arme");
            changed |= ui.toggle(r, &mut s.show_weapon);
            let (l, r) = row(6);
            label!(l, "Balancement de la vue");
            changed |= ui.toggle(r, &mut s.head_bob);
            let (l, r) = row(7);
            label!(l, "FOV dynamique (sprint, dash)");
            changed |= ui.toggle(r, &mut s.dynamic_fov);
            let (l, r) = row(8);
            label!(l, "Inclinaison en wall run");
            changed |= ui.toggle(r, &mut s.camera_tilt);
            let (l, r) = row(9);
            label!(l, "Astuces des parcours");
            changed |= ui.toggle(r, &mut s.show_hints);
            let (l, r) = row(10);
            label!(l, "Fantome du record");
            changed |= ui.toggle(r, &mut s.show_ghost);
        }
        Tab::Performance => {
            let (l, r) = row(0);
            label!(l, "Synchronisation verticale");
            changed |= ui.toggle(r, &mut s.vsync);
            let (l, r) = row(1);
            label!(l, "Images par seconde max");
            let names: Vec<String> =
                FPS_LIMITS.iter().map(|n| if *n == 0 { "Illimite".into() } else { n.to_string() }).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut idx = FPS_LIMITS.iter().position(|n| *n == s.fps_limit).unwrap_or(0);
            if ui.choice(r, &refs, &mut idx) {
                s.fps_limit = FPS_LIMITS[idx];
                changed = true;
            }
            let (l, r) = row(2);
            label!(l, "Qualite graphique");
            let mut preset = s.preset();
            let shown = if preset + 1 == PRESETS.len() { &PRESETS[..] } else { &PRESETS[..PRESETS.len() - 1] };
            if ui.choice(r, shown, &mut preset) {
                s.apply_preset(preset);
                changed = true;
            }
            let (l, r) = row(3);
            label!(l, "Ombres");
            changed |= ui.choice(r, &SHADOW_LEVELS, &mut s.shadows);
            let (l, r) = row(4);
            label!(l, "Echelle de rendu");
            let text = format!("{:.0} %", s.render_scale * 100.0);
            changed |= ui.slider(4, r, &mut s.render_scale, 0.5, 1.0, 0.05, &text);
            let (l, r) = row(5);
            label!(l, "Occlusion ambiante");
            changed |= ui.toggle(r, &mut s.ambient_occlusion);
            let (l, r) = row(6);
            label!(l, "Halo et rayons de lumiere");
            changed |= ui.toggle(r, &mut s.bloom);
            let (l, r) = row(7);
            label!(l, "Afficher les FPS");
            changed |= ui.toggle(r, &mut s.show_fps);
            let (l, r) = row(8);
            label!(l, "Afficher la vitesse");
            changed |= ui.toggle(r, &mut s.show_speed);

            let (l, _) = row(9);
            let info = format!(
                "{:.0} FPS  ({:.2} ms par image, dont processeur {:.2} ms)\n\
                 {} appels de dessin, {} objets affiches, {} hors champ\n\
                 {} triangles",
                perf.fps,
                perf.frame_ms,
                perf.stats.cpu_ms,
                perf.stats.draw_calls,
                perf.stats.instances,
                perf.stats.culled,
                perf.stats.triangles,
            );
            ui.text(l.x, l.y, label_size, ui.theme.text_dim, &info);
            if s.vsync && s.fps_limit == 0 {
                ui.text(l.x, l.y + ui.px(56.0), label_size, ui.theme.text_dim, "La VSync limite les FPS a la frequence de l'ecran.");
            }
        }
        Tab::Sound => {
            let volumes: [(&str, u64, &mut f32); 4] = [
                ("Volume general", 11, &mut s.vol_master),
                ("Effets (arme, pas...)", 12, &mut s.vol_effects),
                ("Ambiance de l'eclipse", 13, &mut s.vol_ambience),
                ("Interface (menus)", 14, &mut s.vol_ui),
            ];
            for (i, (name, id, value)) in volumes.into_iter().enumerate() {
                let (l, r) = row(i);
                label!(l, name);
                let text = format!("{:.0}%", *value * 100.0);
                changed |= ui.slider(id, r, value, 0.0, 1.0, 0.05, &text);
            }
            let (l, r) = row(4);
            label!(l, "Couper le son hors de la fenetre");
            changed |= ui.toggle(r, &mut s.mute_unfocused);
            let (l, _) = row(6);
            let credit = "Bruitages : Kenney (www.kenney.nl), licence CC0.\nAmbiance generee par le jeu.";
            ui.text(l.x, l.y, label_size, ui.theme.text_dim, credit);
        }
    }

    // Pied de page
    let fy = panel.y + panel.h - pad - footer_h;
    let bw = ui.px(220.0);
    let back = ui.button(Rect::new(panel.x + panel.w - pad - bw, fy, bw, footer_h), "Retour");
    if ui.button(Rect::new(panel.x + pad, fy, bw, footer_h), "Par defaut") {
        let d = Settings::default();
        match *tab {
            Tab::Controls => {
                s.sensitivity = d.sensitivity;
                s.invert_y = d.invert_y;
                s.crosshair_size = d.crosshair_size;
                s.crosshair_color = d.crosshair_color;
            }
            Tab::Keys => s.reset_binds(),
            Tab::Graphics => {
                s.fov = d.fov;
                s.msaa = d.msaa;
                s.view_distance = d.view_distance;
                s.detail = d.detail;
                s.fullscreen = d.fullscreen;
                s.show_weapon = d.show_weapon;
                s.head_bob = d.head_bob;
                s.dynamic_fov = d.dynamic_fov;
                s.camera_tilt = d.camera_tilt;
                s.show_hints = d.show_hints;
                s.show_ghost = d.show_ghost;
            }
            Tab::Performance => {
                s.vsync = d.vsync;
                s.fps_limit = d.fps_limit;
                s.show_fps = d.show_fps;
                s.show_speed = d.show_speed;
            }
            Tab::Sound => {
                s.vol_master = d.vol_master;
                s.vol_effects = d.vol_effects;
                s.vol_ambience = d.vol_ambience;
                s.vol_ui = d.vol_ui;
                s.mute_unfocused = d.mute_unfocused;
            }
        }
        changed = true;
    }
    result.changed |= changed;
    back
}

/// Réticule (partagé avec le HUD pour l'aperçu).
pub fn draw_crosshair(frame: &mut Frame, c: Vec2, s: &Settings, spread: f32, hit: bool) {
    let k = s.crosshair_size * (frame.screen_size().y / 720.0).max(0.75);
    let color = if hit {
        Color::hex(0xff4040)
    } else {
        Color::hex(CROSSHAIR_COLORS[s.crosshair_color.min(CROSSHAIR_COLORS.len() - 1)].1).with_alpha(0.95)
    };
    let gap = (if hit { 7.0 } else { 5.0 } + spread) * k;
    let (len, th) = ((8.0 * k).round(), (2.0 * k).round().max(1.0));
    let outline = Color::BLACK.with_alpha(0.5);
    for (draw_color, grow) in [(outline, 1.0), (color, 0.0)] {
        frame.ui_rect_centered(c.x - gap - len * 0.5, c.y, len + 2.0 * grow, th + 2.0 * grow, draw_color);
        frame.ui_rect_centered(c.x + gap + len * 0.5, c.y, len + 2.0 * grow, th + 2.0 * grow, draw_color);
        frame.ui_rect_centered(c.x, c.y - gap - len * 0.5, th + 2.0 * grow, len + 2.0 * grow, draw_color);
        frame.ui_rect_centered(c.x, c.y + gap + len * 0.5, th + 2.0 * grow, len + 2.0 * grow, draw_color);
        frame.ui_rect_centered(c.x, c.y, th + 2.0 * grow, th + 2.0 * grow, draw_color);
    }
}

/// Thème des menus : noir, os et rouge sang.
fn theme() -> Theme {
    Theme {
        panel: Color::hex(0x0c0809).with_alpha(0.96),
        border: Color::hex(0x3a1414),
        text: Color::hex(0xe8dcc4),
        text_dim: Color::hex(0x9a8a78),
        accent: Color::hex(0xd8261a),
        widget: Color::hex(0x1c1214),
        widget_hover: Color::hex(0x2c1a1c),
        widget_active: Color::hex(0x40242a),
    }
}
