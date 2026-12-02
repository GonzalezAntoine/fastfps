//! Speedrun : chronomètre, temps intermédiaires (splits) et records.
//!
//! Un « split » est pris à chaque cible détruite (la 1re, la 2e… peu importe laquelle) :
//! on compare au même moment de la meilleure course (« PB ») et au meilleur segment
//! jamais réalisé (« gold »). Les records sont sauvegardés dans `records.cfg`.

use std::fmt::Write as _;
use std::path::PathBuf;

pub const MAX_RECORDS: usize = 10;

#[derive(Clone, Copy, Debug)]
pub struct RunRecord {
    pub time: f32,
    pub deaths: u32,
    /// Date (secondes depuis 1970).
    pub date: u64,
}

#[derive(Default, Debug)]
pub struct Records {
    /// Meilleures courses, de la plus rapide à la plus lente.
    pub runs: Vec<RunRecord>,
    /// Splits de la meilleure course.
    pub pb_splits: Vec<f32>,
    /// Meilleur temps réalisé sur chaque segment (entre deux cibles).
    pub gold: Vec<f32>,
    /// Fichier de sauvegarde (vide = défi « Le Calvaire »).
    pub file: String,
}

fn parse_list(v: &str) -> Vec<f32> {
    v.split(',').filter_map(|x| x.trim().parse().ok()).collect()
}

fn join(v: &[f32]) -> String {
    v.iter().map(|x| format!("{x:.4}")).collect::<Vec<_>>().join(",")
}

impl Records {
    fn path(&self) -> PathBuf {
        let file = if self.file.is_empty() { "records.cfg" } else { &self.file };
        crate::data_dir().join(file)
    }

    /// Records du défi « Le Calvaire ».
    pub fn load() -> Self {
        Self::load_file("")
    }

    /// Records d'une carte perso.
    pub fn load_map(map_file: &str) -> Self {
        Self::load_file(&format!("records_{map_file}.cfg"))
    }

    fn load_file(file: &str) -> Self {
        let mut r = Records { file: file.to_string(), ..Default::default() };
        let Ok(text) = std::fs::read_to_string(r.path()) else { return r };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim() {
                "pb_splits" => r.pb_splits = parse_list(v),
                "gold" => r.gold = parse_list(v),
                "run" => {
                    let parts: Vec<&str> = v.split(';').collect();
                    if let [time, deaths, date] = parts[..] {
                        if let (Ok(time), Ok(deaths), Ok(date)) = (time.parse(), deaths.parse(), date.parse()) {
                            r.runs.push(RunRecord { time, deaths, date });
                        }
                    }
                }
                _ => {}
            }
        }
        r.runs.sort_by(|a, b| a.time.total_cmp(&b.time));
        r.runs.truncate(MAX_RECORDS);
        r
    }

    pub fn save(&self) {
        let mut out = String::from("# Records du défi « Le Calvaire »\n");
        let _ = writeln!(out, "pb_splits={}", join(&self.pb_splits));
        let _ = writeln!(out, "gold={}", join(&self.gold));
        for run in &self.runs {
            let _ = writeln!(out, "run={:.4};{};{}", run.time, run.deaths, run.date);
        }
        if let Err(e) = std::fs::write(self.path(), out) {
            log::warn!("Impossible d'enregistrer les records : {e}");
        }
    }

    pub fn best(&self) -> Option<f32> {
        self.runs.first().map(|r| r.time)
    }

    /// Somme des meilleurs segments : le temps « parfait » atteignable.
    pub fn sum_of_best(&self, targets: usize) -> Option<f32> {
        (self.gold.len() == targets && targets > 0).then(|| self.gold.iter().sum())
    }

    /// Ajoute une course terminée (sans écrire sur le disque : appeler `save`).
    /// Renvoie son classement (0 = record) si elle entre au top.
    pub fn submit(&mut self, time: f32, deaths: u32, splits: &[f32]) -> Option<usize> {
        if self.best().is_none_or(|b| time < b) {
            self.pb_splits = splits.to_vec();
        }
        self.update_gold(splits);
        let date = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let rank = self.runs.iter().filter(|r| r.time <= time).count();
        self.runs.insert(rank, RunRecord { time, deaths, date });
        self.runs.truncate(MAX_RECORDS);
        (rank < MAX_RECORDS).then_some(rank)
    }

    /// Met à jour les meilleurs segments (appelé aussi pour les courses non terminées).
    pub fn update_gold(&mut self, splits: &[f32]) {
        for (i, &t) in splits.iter().enumerate() {
            let segment = t - if i == 0 { 0.0 } else { splits[i - 1] };
            if i < self.gold.len() {
                self.gold[i] = self.gold[i].min(segment);
            } else if i == self.gold.len() {
                self.gold.push(segment);
            }
        }
    }

    /// Écart avec la meilleure course au même split (négatif = en avance).
    pub fn delta(&self, index: usize, time: f32) -> Option<f32> {
        self.pb_splits.get(index).map(|pb| time - pb)
    }

    /// Le segment qui vient d'être fait est-il le meilleur jamais réalisé ?
    pub fn is_gold(&self, index: usize, splits: &[f32]) -> bool {
        let segment = splits[index] - if index == 0 { 0.0 } else { splits[index - 1] };
        self.gold.get(index).is_none_or(|g| segment < *g)
    }
}

/// Dernier split affiché à l'écran.
#[derive(Clone, Copy, Debug)]
pub struct SplitPopup {
    pub index: usize,
    pub time: f32,
    pub delta: Option<f32>,
    pub gold: bool,
    pub shown: f32,
}

/// Course en cours.
#[derive(Debug, Default)]
pub struct Run {
    pub time: f32,
    pub running: bool,
    pub finished: bool,
    pub splits: Vec<f32>,
    pub deaths: u32,
    /// Index du dernier checkpoint atteint.
    pub checkpoint: usize,
    pub popup: Option<SplitPopup>,
}

/// Résultat affiché à la fin d'une course.
#[derive(Clone, Copy, Debug)]
pub struct Results {
    pub time: f32,
    pub deaths: u32,
    pub rank: Option<usize>,
    pub previous_best: Option<f32>,
}

impl Results {
    pub fn is_record(&self) -> bool {
        self.rank == Some(0)
    }
}

/// `mm:ss.cc`
pub fn format_time(t: f32) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{:02}:{:02}.{:02}", cs / 6000, (cs / 100) % 60, cs % 100)
}

/// `+1.23` / `-0.45`
pub fn format_delta(d: f32) -> String {
    let sign = if d < 0.0 { '-' } else { '+' };
    let a = d.abs();
    if a >= 60.0 {
        format!("{sign}{}", format_time(a))
    } else {
        format!("{sign}{a:.2}")
    }
}

/// `jj/mm/aaaa` (heure UTC).
pub fn format_date(unix: u64) -> String {
    // Algorithme « civil from days » (Howard Hinnant)
    let z = (unix / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{d:02}/{m:02}/{y}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_time(83.456), "01:23.46");
        assert_eq!(format_delta(-0.5), "-0.50");
        assert_eq!(format_delta(2.0), "+2.00");
        assert_eq!(format_date(0), "01/01/1970");
        assert_eq!(format_date(1_796_083_200), "01/12/2026");
    }

    #[test]
    fn classement_et_segments() {
        let mut r = Records::default();
        assert_eq!(r.submit(50.0, 1, &[10.0, 30.0, 50.0]), Some(0));
        assert_eq!(r.submit(60.0, 0, &[8.0, 35.0, 60.0]), Some(1));
        assert_eq!(r.submit(45.0, 0, &[12.0, 28.0, 45.0]), Some(0));
        assert_eq!(r.best(), Some(45.0));
        assert_eq!(r.pb_splits, vec![12.0, 28.0, 45.0]);
        // Meilleurs segments : 8 (2e course), 16 (3e), 17 (3e)
        assert_eq!(r.gold, vec![8.0, 16.0, 17.0]);
        assert_eq!(r.sum_of_best(3), Some(41.0));
        assert_eq!(r.delta(1, 27.0), Some(-1.0));
    }
}
