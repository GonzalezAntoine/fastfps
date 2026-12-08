//! Bibliothèque de sons du jeu.
//!
//! Les bruitages viennent des packs **Kenney** (www.kenney.nl, licence CC0) et sont
//! intégrés dans l'exécutable (`include_bytes!`) : rien à installer à côté du jeu.
//! L'ambiance de l'éclipse (drone grave + vent) est générée par code au démarrage.

use std::f32::consts::TAU;

use fastfps_engine::noise::Rng;
use fastfps_engine::prelude::*;

macro_rules! ogg {
    ($name:literal) => {
        include_bytes!(concat!("../assets/sounds/", $name, ".ogg")).as_slice()
    };
}

fn load(bytes: &[u8]) -> Sound {
    Sound::from_ogg(bytes).unwrap_or_else(|e| {
        log::warn!("Son illisible : {e}");
        Sound::from_samples(vec![0.0], 22_050)
    })
}

fn load_all(list: &[&[u8]]) -> Vec<Sound> {
    list.iter().map(|b| load(b)).collect()
}

pub struct Sfx {
    pub gun: Vec<Sound>,
    pub gun_click: Sound,
    pub impact: Vec<Sound>,
    pub boom: Vec<Sound>,
    pub slime: Vec<Sound>,
    pub thruster: Vec<Sound>,
    pub force: Vec<Sound>,
    pub laser: Vec<Sound>,
    pub steps: Vec<Sound>,
    pub cloth: Vec<Sound>,
    pub thud: Sound,
    pub slash: Vec<Sound>,
    pub ui_click: Sound,
    pub ui_back: Sound,
    pub ui_toggle: Sound,
    pub ui_open: Sound,
    pub ui_close: Sound,
    pub bong: Sound,
    pub confirm: Sound,
    pub confirm_big: Sound,
    pub scratch: Sound,
    pub glass: Sound,
    pub glitch: Sound,
    pub drop: Sound,
    pub record: Sound,
    pub error: Sound,
    pub tick: Sound,
    pub ambience: Sound,
    rng: Rng,
}

impl Sfx {
    pub fn load() -> Self {
        Self {
            gun: load_all(&[
                ogg!("explosionCrunch_000"),
                ogg!("explosionCrunch_001"),
                ogg!("explosionCrunch_002"),
                ogg!("explosionCrunch_003"),
                ogg!("explosionCrunch_004"),
            ]),
            gun_click: load(ogg!("metalClick")),
            impact: load_all(&[
                ogg!("impactMetal_000"),
                ogg!("impactMetal_001"),
                ogg!("impactMetal_002"),
                ogg!("impactMetal_003"),
                ogg!("impactMetal_004"),
            ]),
            boom: load_all(&[ogg!("lowFrequency_explosion_000"), ogg!("lowFrequency_explosion_001")]),
            slime: load_all(&[ogg!("slime_000"), ogg!("slime_001")]),
            thruster: load_all(&[
                ogg!("thrusterFire_000"),
                ogg!("thrusterFire_001"),
                ogg!("thrusterFire_002"),
                ogg!("thrusterFire_003"),
                ogg!("thrusterFire_004"),
            ]),
            force: load_all(&[ogg!("forceField_000"), ogg!("forceField_001"), ogg!("forceField_002")]),
            laser: load_all(&[ogg!("laserRetro_000"), ogg!("laserRetro_001"), ogg!("laserRetro_002")]),
            steps: load_all(&[
                ogg!("footstep00"),
                ogg!("footstep01"),
                ogg!("footstep02"),
                ogg!("footstep03"),
                ogg!("footstep04"),
                ogg!("footstep05"),
                ogg!("footstep06"),
                ogg!("footstep07"),
                ogg!("footstep08"),
                ogg!("footstep09"),
            ]),
            cloth: load_all(&[ogg!("cloth1"), ogg!("cloth2"), ogg!("cloth3"), ogg!("cloth4")]),
            thud: load(ogg!("dropLeather")),
            slash: load_all(&[ogg!("knifeSlice"), ogg!("knifeSlice2"), ogg!("drawKnife1")]),
            ui_click: load(ogg!("click_002")),
            ui_back: load(ogg!("back_001")),
            ui_toggle: load(ogg!("toggle_001")),
            ui_open: load(ogg!("open_002")),
            ui_close: load(ogg!("close_001")),
            bong: load(ogg!("bong_001")),
            confirm: load(ogg!("confirmation_002")),
            confirm_big: load(ogg!("confirmation_004")),
            scratch: load(ogg!("scratch_002")),
            glass: load(ogg!("glass_003")),
            glitch: load(ogg!("glitch_001")),
            drop: load(ogg!("drop_001")),
            record: load(ogg!("maximize_006")),
            error: load(ogg!("error_005")),
            tick: load(ogg!("tick_002")),
            ambience: ambience(),
            rng: Rng::new(4242),
        }
    }

    /// Une variante au hasard d'un groupe de sons.
    pub fn any(&mut self, group: impl Fn(&Sfx) -> &[Sound]) -> Sound {
        let n = group(self).len().max(1) as u32;
        let i = self.rng.below(n) as usize;
        group(self)[i.min(group(self).len().saturating_sub(1))].clone()
    }

    /// Légère variation de hauteur, pour qu'un son répété ne lasse pas.
    pub fn vary(&mut self, base: f32) -> f32 {
        base * self.rng.range(0.93, 1.07)
    }
}

/// Ambiance de l'éclipse : drone grave qui respire, vent, grondements lointains.
/// Boucle parfaite de 24 s (fondu entre la fin et le début).
fn ambience() -> Sound {
    const SR: f32 = 22_050.0;
    const LOOP: f32 = 24.0;
    const FADE: f32 = 2.0;
    let n = ((LOOP + FADE) * SR) as usize;
    let mut out = vec![0.0f32; n];
    let mut rng = Rng::new(77);
    // Fréquences multiples de 1/LOOP : les sinus bouclent sans couture.
    let snap = |f: f32| (f * LOOP).round() / LOOP;
    let tones = [
        (snap(41.2), 0.32),
        (snap(61.7), 0.18),
        (snap(82.4), 0.12),
        (snap(82.4) + 2.0 / LOOP, 0.10), // léger battement
        (snap(123.5), 0.04),
        (snap(196.0), 0.015),
    ];
    let (mut lp1, mut lp2, mut hp_a, mut hp_b) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (i, s) in out.iter_mut().enumerate() {
        let t = i as f32 / SR;
        let mut v = 0.0;
        for (k, (f, a)) in tones.iter().enumerate() {
            let breathe = 0.55 + 0.45 * (TAU * (k as f32 + 1.0) / LOOP * t + k as f32 * 1.7).sin();
            v += a * breathe * (TAU * f * t).sin();
        }
        // Grondement sourd (bruit filtré très bas)
        let white = rng.range(-1.0, 1.0);
        lp1 += (white - lp1) * 0.02;
        lp2 += (lp1 - lp2) * 0.02;
        v += lp2 * 4.0 * (0.6 + 0.4 * (TAU * 2.0 / LOOP * t).sin());
        // Vent : bande de bruit plus aiguë qui va et vient
        hp_a += (white - hp_a) * 0.12;
        hp_b += (white - hp_b) * 0.035;
        let gust = (0.5 + 0.5 * (TAU * 3.0 / LOOP * t + 1.3).sin()).powi(2);
        v += (hp_a - hp_b) * 0.35 * gust;
        // Houle lointaine toutes les 8 s
        let swell = (TAU * t / 8.0).sin().max(0.0).powi(6);
        v += swell * 0.22 * (TAU * snap(30.0) * t).sin();
        *s = v;
    }
    let l = (LOOP * SR) as usize;
    let fade = (FADE * SR) as usize;
    for i in 0..fade {
        let a = i as f32 / fade as f32;
        out[i] = out[i] * a + out[l + i] * (1.0 - a);
    }
    out.truncate(l);
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    for s in &mut out {
        *s *= 0.7 / peak;
    }
    Sound::from_samples(out, SR as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tous_les_sons_se_decodent() {
        let s = Sfx::load();
        let all: Vec<&Sound> = s
            .gun
            .iter()
            .chain(&s.impact)
            .chain(&s.boom)
            .chain(&s.slime)
            .chain(&s.thruster)
            .chain(&s.force)
            .chain(&s.laser)
            .chain(&s.steps)
            .chain(&s.cloth)
            .chain(&s.slash)
            .chain([&s.gun_click, &s.thud, &s.ui_click, &s.bong, &s.confirm_big, &s.record, &s.tick])
            .collect();
        for (i, snd) in all.iter().enumerate() {
            // Le plus court (un « tic » d'interface) dure ~15 ms ; un son illisible n'a qu'un échantillon.
            assert!(snd.duration() > 0.005, "son n°{i} illisible ({} s)", snd.duration());
            assert!(snd.duration() < 10.0, "son n°{i} trop long");
        }
        assert!((s.ambience.duration() - 24.0).abs() < 0.01);
    }
}
