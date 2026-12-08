//! Audio : mixeur logiciel sur la sortie son du système (cpal) + décodage OGG Vorbis (lewton).
//!
//! - [`Sound`] : un son chargé en mémoire (mono), partagé sans copie entre les lectures.
//! - [`Audio`] : joue des sons « à plat » (interface, arme), positionnés en 3D
//!   (volume selon la distance, gauche/droite selon la direction) ou en boucle (ambiance).
//! - Quatre volumes : général, effets, ambiance, interface.
//!
//! S'il n'y a pas de périphérique audio, tout continue de fonctionner en silence.

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use glam::Vec3;

/// Un son mono en mémoire.
#[derive(Clone, Debug)]
pub struct Sound {
    samples: Arc<[f32]>,
    rate: u32,
}

impl Sound {
    /// Décode un fichier OGG Vorbis (mixé en mono).
    pub fn from_ogg(bytes: &[u8]) -> Result<Sound, String> {
        let mut reader = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes))
            .map_err(|e| format!("OGG invalide : {e:?}"))?;
        let channels = reader.ident_hdr.audio_channels.max(1) as usize;
        let rate = reader.ident_hdr.audio_sample_rate;
        let mut mono = Vec::new();
        while let Some(packet) = reader.read_dec_packet_itl().map_err(|e| format!("OGG illisible : {e:?}"))? {
            let norm = 1.0 / (channels as f32 * 32768.0);
            mono.extend(packet.chunks_exact(channels).map(|f| f.iter().map(|&s| s as f32).sum::<f32>() * norm));
        }
        if mono.is_empty() {
            return Err("son vide".into());
        }
        Ok(Sound { samples: mono.into(), rate })
    }

    /// Son construit à partir d'échantillons (son généré par code).
    pub fn from_samples(samples: Vec<f32>, rate: u32) -> Sound {
        let samples = if samples.is_empty() { vec![0.0] } else { samples };
        Sound { samples: samples.into(), rate: rate.max(1) }
    }

    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }
}

/// Canal de volume d'un son.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Effects = 0,
    Ambience = 1,
    Ui = 2,
}

/// Identifiant d'une lecture (pour l'arrêter ou changer son volume).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(u64);

/// Options d'une lecture.
#[derive(Clone, Copy, Debug)]
pub struct PlayParams {
    pub volume: f32,
    /// Vitesse de lecture (1 = normal, 2 = une octave plus aigu).
    pub pitch: f32,
    pub bus: Bus,
    pub looping: bool,
    /// Position 3D (`None` = son « à plat », centré).
    pub position: Option<Vec3>,
    /// Distance au-delà de laquelle le son n'est plus audible.
    pub max_distance: f32,
}

impl Default for PlayParams {
    fn default() -> Self {
        Self { volume: 1.0, pitch: 1.0, bus: Bus::Effects, looping: false, position: None, max_distance: 60.0 }
    }
}

struct Voice {
    id: u64,
    samples: Arc<[f32]>,
    pos: f64,
    step: f64,
    looping: bool,
    bus: usize,
    /// Gain gauche/droite visé et actuel (lissé pour éviter les clics).
    target: [f32; 2],
    current: [f32; 2],
    stopping: bool,
}

const MAX_VOICES: usize = 64;

struct Mixer {
    voices: Vec<Voice>,
    out_rate: u32,
    bus_gain: [f32; 3],
    master: f32,
}

impl Mixer {
    fn mix(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        let frames = out.len() / channels.max(1);
        let bus = self.bus_gain.map(|g| g * self.master);
        // Lissage du gain : ~5 ms pour atteindre la cible
        let smooth = 1.0 - (-1.0 / (0.005 * self.out_rate as f32)).exp();
        for v in &mut self.voices {
            let len = v.samples.len();
            let g = bus[v.bus];
            for f in 0..frames {
                let mut idx = v.pos as usize;
                if idx + 1 >= len {
                    if v.looping && len > 1 {
                        v.pos -= (len - 1) as f64;
                        idx = v.pos as usize;
                    } else {
                        v.stopping = true;
                        v.current = [0.0; 2];
                        break;
                    }
                }
                let frac = (v.pos - idx as f64) as f32;
                let s = v.samples[idx] + (v.samples[idx + 1] - v.samples[idx]) * frac;
                for c in 0..2 {
                    v.current[c] += (v.target[c] - v.current[c]) * smooth;
                }
                let base = f * channels;
                if channels >= 2 {
                    out[base] += s * v.current[0] * g;
                    out[base + 1] += s * v.current[1] * g;
                } else {
                    out[base] += s * (v.current[0] + v.current[1]) * 0.5 * g;
                }
                v.pos += v.step;
            }
        }
        // Les voix arrêtées disparaissent une fois leur fondu terminé.
        self.voices.retain(|v| !(v.stopping && v.current[0].abs() < 1e-3 && v.current[1].abs() < 1e-3));
        // Limiteur doux : évite la saturation quand beaucoup de sons se superposent.
        for s in out.iter_mut() {
            *s = s.clamp(-1.5, 1.5);
            *s = *s - *s * *s * *s / 6.75;
        }
    }
}

/// Position et orientation de « l'oreille » (la caméra).
#[derive(Clone, Copy, Debug)]
struct Listener {
    position: Vec3,
    right: Vec3,
}

pub struct Audio {
    mixer: Option<Arc<Mutex<Mixer>>>,
    _stream: Option<cpal::Stream>,
    next_id: u64,
    listener: Listener,
}

impl Audio {
    pub(crate) fn new() -> Self {
        match Self::open() {
            Ok((mixer, stream)) => Self { mixer: Some(mixer), _stream: Some(stream), next_id: 1, listener: default_listener() },
            Err(e) => {
                log::warn!("Audio désactivé : {e}");
                Self::silent()
            }
        }
    }

    /// Audio sans sortie (tests, machine sans carte son).
    pub fn silent() -> Self {
        Self { mixer: None, _stream: None, next_id: 1, listener: default_listener() }
    }

    fn open() -> Result<(Arc<Mutex<Mixer>>, cpal::Stream), String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("aucune sortie audio")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let channels = config.channels as usize;
        let mixer = Arc::new(Mutex::new(Mixer {
            voices: Vec::with_capacity(MAX_VOICES),
            out_rate: config.sample_rate.0,
            bus_gain: [1.0; 3],
            master: 1.0,
        }));
        let err = |e| log::warn!("Erreur audio : {e}");
        let m = mixer.clone();
        let mut scratch: Vec<f32> = Vec::new();
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _| match m.lock() {
                    Ok(mut mx) => mx.mix(data, channels),
                    Err(_) => data.fill(0.0),
                },
                err,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    scratch.resize(data.len(), 0.0);
                    match m.lock() {
                        Ok(mut mx) => mx.mix(&mut scratch, channels),
                        Err(_) => scratch.fill(0.0),
                    }
                    for (d, s) in data.iter_mut().zip(&scratch) {
                        *d = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    }
                },
                err,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_output_stream(
                &config,
                move |data: &mut [u16], _| {
                    scratch.resize(data.len(), 0.0);
                    match m.lock() {
                        Ok(mut mx) => mx.mix(&mut scratch, channels),
                        Err(_) => scratch.fill(0.0),
                    }
                    for (d, s) in data.iter_mut().zip(&scratch) {
                        *d = ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                    }
                },
                err,
                None,
            ),
            other => return Err(format!("format audio non géré : {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok((mixer, stream))
    }

    pub fn enabled(&self) -> bool {
        self.mixer.is_some()
    }

    /// Volumes (0..1) : général, effets, ambiance, interface.
    pub fn set_volumes(&mut self, master: f32, effects: f32, ambience: f32, ui: f32) {
        if let Some(m) = &self.mixer {
            if let Ok(mut mx) = m.lock() {
                mx.master = master.clamp(0.0, 1.0);
                mx.bus_gain = [effects, ambience, ui].map(|v| v.clamp(0.0, 1.0));
            }
        }
    }

    /// Position de l'auditeur (généralement la caméra).
    pub fn set_listener(&mut self, position: Vec3, right: Vec3) {
        self.listener = Listener { position, right: right.normalize_or_zero() };
    }

    /// Gains gauche/droite d'un son selon sa position.
    fn gains(&self, p: &PlayParams) -> [f32; 2] {
        let v = p.volume.max(0.0);
        match p.position {
            None => [v; 2],
            Some(pos) => {
                let to = pos - self.listener.position;
                let d = to.length();
                let att = (1.0 - d / p.max_distance.max(1.0)).clamp(0.0, 1.0);
                let att = att * att;
                let side = if d > 0.5 { to.normalize().dot(self.listener.right).clamp(-1.0, 1.0) * 0.8 } else { 0.0 };
                // Panoramique à puissance constante (centre = 1, 1)
                let l = ((1.0 - side) * 0.5).sqrt() * std::f32::consts::SQRT_2;
                let r = ((1.0 + side) * 0.5).sqrt() * std::f32::consts::SQRT_2;
                [v * att * l, v * att * r]
            }
        }
    }

    /// Joue un son. Renvoie un identifiant (inutile pour les sons courts).
    pub fn play(&mut self, sound: &Sound, params: PlayParams) -> VoiceId {
        let id = self.next_id;
        self.next_id += 1;
        let gains = self.gains(&params);
        let Some(m) = &self.mixer else { return VoiceId(id) };
        // Un son 3D inaudible n'occupe pas de voix.
        if params.position.is_some() && !params.looping && gains[0] + gains[1] < 1e-4 {
            return VoiceId(id);
        }
        if let Ok(mut mx) = m.lock() {
            if mx.voices.len() >= MAX_VOICES {
                // On sacrifie le plus ancien son non bouclé.
                if let Some(i) = mx.voices.iter().position(|v| !v.looping) {
                    mx.voices.remove(i);
                } else {
                    return VoiceId(id);
                }
            }
            let step = params.pitch.max(0.05) as f64 * sound.rate as f64 / mx.out_rate as f64;
            mx.voices.push(Voice {
                id,
                samples: sound.samples.clone(),
                pos: 0.0,
                step,
                looping: params.looping,
                bus: params.bus as usize,
                target: gains,
                current: if params.looping { [0.0; 2] } else { gains },
                stopping: false,
            });
        }
        VoiceId(id)
    }

    /// Raccourci : son d'effet centré.
    pub fn play_2d(&mut self, sound: &Sound, volume: f32, pitch: f32) {
        self.play(sound, PlayParams { volume, pitch, ..Default::default() });
    }

    /// Raccourci : son positionné dans le monde.
    pub fn play_at(&mut self, sound: &Sound, position: Vec3, volume: f32, pitch: f32) {
        self.play(sound, PlayParams { volume, pitch, position: Some(position), ..Default::default() });
    }

    /// Raccourci : son d'interface.
    pub fn play_ui(&mut self, sound: &Sound, volume: f32, pitch: f32) {
        self.play(sound, PlayParams { volume, pitch, bus: Bus::Ui, ..Default::default() });
    }

    /// Change le volume d'une lecture en cours (avec fondu).
    pub fn set_voice_volume(&mut self, id: VoiceId, volume: f32) {
        if let Some(m) = &self.mixer {
            if let Ok(mut mx) = m.lock() {
                if let Some(v) = mx.voices.iter_mut().find(|v| v.id == id.0) {
                    v.target = [volume.max(0.0); 2];
                }
            }
        }
    }

    /// Arrête une lecture (fondu de quelques millisecondes).
    pub fn stop(&mut self, id: VoiceId) {
        if let Some(m) = &self.mixer {
            if let Ok(mut mx) = m.lock() {
                if let Some(v) = mx.voices.iter_mut().find(|v| v.id == id.0) {
                    v.stopping = true;
                    v.target = [0.0; 2];
                }
            }
        }
    }

    /// Nombre de sons en cours (debug).
    pub fn voice_count(&self) -> usize {
        self.mixer.as_ref().and_then(|m| m.lock().ok().map(|mx| mx.voices.len())).unwrap_or(0)
    }
}

fn default_listener() -> Listener {
    Listener { position: Vec3::ZERO, right: Vec3::X }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixer() -> Mixer {
        Mixer { voices: Vec::new(), out_rate: 48_000, bus_gain: [1.0; 3], master: 1.0 }
    }

    #[test]
    fn un_son_se_mixe_puis_disparait() {
        let mut m = mixer();
        m.voices.push(Voice {
            id: 1,
            samples: vec![0.5; 100].into(),
            pos: 0.0,
            step: 1.0,
            looping: false,
            bus: 0,
            target: [1.0; 2],
            current: [1.0; 2],
            stopping: false,
        });
        let mut out = vec![0.0; 64];
        m.mix(&mut out, 2);
        assert!(out[0] > 0.3 && out[1] > 0.3);
        let mut out = vec![0.0; 512];
        m.mix(&mut out, 2);
        assert!(m.voices.is_empty(), "le son terminé doit être retiré");
    }

    #[test]
    fn une_boucle_continue() {
        let mut m = mixer();
        m.voices.push(Voice {
            id: 1,
            samples: vec![0.2; 10].into(),
            pos: 0.0,
            step: 1.0,
            looping: true,
            bus: 1,
            target: [1.0; 2],
            current: [1.0; 2],
            stopping: false,
        });
        let mut out = vec![0.0; 2000];
        m.mix(&mut out, 2);
        assert_eq!(m.voices.len(), 1);
        assert!(out[1998].abs() > 0.1);
    }

    #[test]
    fn son_3d_lointain_et_panoramique() {
        let mut a = Audio::silent();
        a.set_listener(Vec3::ZERO, Vec3::X);
        let right = a.gains(&PlayParams { position: Some(Vec3::new(5.0, 0.0, 0.0)), ..Default::default() });
        assert!(right[1] > right[0], "un son à droite doit être plus fort à droite");
        let far = a.gains(&PlayParams { position: Some(Vec3::new(0.0, 0.0, 100.0)), ..Default::default() });
        assert_eq!(far, [0.0, 0.0]);
    }
}
