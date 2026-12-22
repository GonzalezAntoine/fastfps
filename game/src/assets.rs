//! Modèles du jeu remplaçables par des fichiers `.glb` faits dans Blender.
//!
//! Pour chaque modèle, on prend le premier trouvé :
//! 1. le fichier sur le disque : `game/assets/models/` quand on développe, sinon le dossier
//!    `models` des données du joueur ;
//! 2. le fichier intégré à l'exécutable à la compilation (voir `build.rs`) ;
//! 3. le modèle d'origine, généré par code (`models.rs`).
//!
//! Les fichiers du disque sont surveillés : un nouvel export depuis Blender apparaît en jeu.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fastfps_engine::prelude::*;

use crate::models;

include!(concat!(env!("OUT_DIR"), "/models.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelId {
    Weapon,
    Gauntlet,
    Ghoul,
    Brute,
    Eye,
    Soul,
    Crate,
    Wall,
    Brazier,
    Pad,
    Shrine,
    Sword,
}

impl ModelId {
    pub const ALL: [ModelId; 12] = [
        ModelId::Weapon,
        ModelId::Gauntlet,
        ModelId::Ghoul,
        ModelId::Brute,
        ModelId::Eye,
        ModelId::Soul,
        ModelId::Crate,
        ModelId::Wall,
        ModelId::Brazier,
        ModelId::Pad,
        ModelId::Shrine,
        ModelId::Sword,
    ];

    /// Nom du fichier, sans `.glb`.
    pub fn name(self) -> &'static str {
        match self {
            ModelId::Weapon => "arme",
            ModelId::Gauntlet => "gantelet",
            ModelId::Ghoul => "goule",
            ModelId::Brute => "brute",
            ModelId::Eye => "oeil",
            ModelId::Soul => "ame",
            ModelId::Crate => "caisse",
            ModelId::Wall => "rempart",
            ModelId::Brazier => "brasero",
            ModelId::Pad => "tremplin",
            ModelId::Shrine => "reliquaire",
            ModelId::Sword => "epee",
        }
    }

    fn from_name(name: &str) -> Option<ModelId> {
        Self::ALL.into_iter().find(|id| id.name() == name)
    }

    /// Le jeu dessine-t-il les parties lumineuses à part ?
    fn has_glow(self) -> bool {
        matches!(
            self,
            ModelId::Weapon | ModelId::Ghoul | ModelId::Brute | ModelId::Eye | ModelId::Pad | ModelId::Shrine
        )
    }

    /// Le décor sert aussi aux collisions, calculées au lancement : pas de changement en direct.
    pub fn is_scenery(self) -> bool {
        matches!(
            self,
            ModelId::Crate | ModelId::Wall | ModelId::Brazier | ModelId::Pad | ModelId::Shrine | ModelId::Sword
        )
    }

    /// Modèle d'origine, généré par code.
    pub fn builtin(self) -> Model {
        let (body, glow) = match self {
            ModelId::Weapon => (models::hand_cannon(), models::hand_cannon_runes()),
            ModelId::Gauntlet => (models::gauntlet(), MeshData::default()),
            ModelId::Ghoul => (models::ghoul(), models::ghoul_eyes()),
            ModelId::Brute => (models::brute(), models::brute_eyes()),
            ModelId::Eye => (models::eye_body(), models::eye_iris()),
            ModelId::Soul => (models::soul_orb(), MeshData::default()),
            ModelId::Crate => (models::iron_crate(1.6), MeshData::default()),
            ModelId::Wall => (models::castle_wall(9.0, 5.0, 1.2), MeshData::default()),
            ModelId::Brazier => (models::brazier(), MeshData::default()),
            ModelId::Pad => (models::rune_pad_base(), models::rune_pad_glow()),
            ModelId::Shrine => (models::shrine(), models::shrine_runes()),
            ModelId::Sword => (models::giant_sword(), MeshData::default()),
        };
        // Les couleurs hors palette : peau et carapace pour les démons, pierre pour le reste.
        let other = match self {
            ModelId::Ghoul | ModelId::Brute | ModelId::Eye => models::FLESH,
            ModelId::Soul => models::SMOOTH,
            _ => Surface::default(),
        };
        Model { body: models::dress(body, other), glow: models::dress(glow, models::SMOOTH) }
    }
}

/// Dossier des modèles sur le disque, et `true` si c'est celui du projet.
fn disk_dir() -> (PathBuf, bool) {
    let from_cargo = std::env::var_os("CARGO_MANIFEST_DIR").map(|d| PathBuf::from(d).join("assets/models"));
    for dir in from_cargo.into_iter().chain([PathBuf::from("game/assets/models")]) {
        if dir.is_dir() {
            return (dir, true);
        }
    }
    (crate::data_dir().join("models"), false)
}

/// Prépare un modèle pour le jeu : parties lumineuses au bon endroit, aucun mesh vide.
fn prepare(id: ModelId, mut model: Model) -> Model {
    if !id.has_glow() {
        let glow = std::mem::take(&mut model.glow);
        model.body.append(&glow, Mat4::IDENTITY);
    }
    for part in [&mut model.body, &mut model.glow] {
        if part.is_empty() {
            // Le GPU refuse un mesh vide : un triangle sans surface ne se voit pas.
            part.vertices = vec![Vertex::default(); 3];
            part.indices = vec![0, 1, 2];
        }
    }
    model
}

fn read_file(path: &Path) -> Result<Model, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    Model::from_glb(&bytes)
}

/// Fichier `.glb` du modèle, s'il existe. `Err` : il existe mais il est illisible.
fn custom(id: ModelId) -> Result<Option<Model>, String> {
    let (dir, project) = disk_dir();
    let path = dir.join(format!("{}.glb", id.name()));
    if path.is_file() {
        return read_file(&path).map(Some);
    }
    if project {
        return Ok(None); // en développement, le dossier du projet fait foi
    }
    match EMBEDDED.iter().find(|(name, _)| *name == id.name()) {
        Some((_, bytes)) => Model::from_glb(bytes).map(Some),
        None => Ok(None),
    }
}

/// Modèle à afficher. Un fichier illisible est ignoré (le jeu garde le modèle d'origine).
pub fn load(id: ModelId) -> Model {
    let model = custom(id).unwrap_or_else(|e| {
        log::warn!("{}.glb : {e}", id.name());
        None
    });
    prepare(id, model.unwrap_or_else(|| id.builtin()))
}

/// Bout du canon : le centre de ce qui dépasse le plus vers l'avant (-Z).
pub fn muzzle(weapon: &Model) -> Vec3 {
    let points = || weapon.body.vertices.iter().map(|v| Vec3::from(v.position));
    let front = points().map(|p| p.z).fold(f32::INFINITY, f32::min);
    let tip = Aabb::from_points(points().filter(|p| p.z < front + 0.01));
    tip.center()
}

/// Écrit les modèles d'origine en `.glb` pour les ouvrir dans Blender (bonne taille, bon sens).
/// Ne remplace jamais un fichier existant. Renvoie le nombre de fichiers écrits.
pub fn export_builtin(dir: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(dir)?;
    let mut written = 0;
    for id in ModelId::ALL {
        let path = dir.join(format!("{}.glb", id.name()));
        if !path.exists() {
            std::fs::write(path, id.builtin().to_glb(id.name()))?;
            written += 1;
        }
    }
    Ok(written)
}

/// Date et taille d'un fichier : change à chaque export.
type Stamp = (SystemTime, u64);

/// Ce que la surveillance a remarqué.
pub enum Change {
    /// Nouveau modèle à afficher tout de suite.
    Reload(ModelId, Box<Model>, String),
    /// Simple message pour le joueur.
    Message(String),
}

/// Surveille le dossier des modèles.
pub struct Watcher {
    dir: PathBuf,
    timer: f32,
    /// État pris en compte.
    known: HashMap<String, Stamp>,
    /// État vu au dernier passage : on attend qu'il se stabilise (Blender a fini d'écrire).
    last: HashMap<String, Stamp>,
}

impl Watcher {
    const INTERVAL: f32 = 0.5;

    /// Renvoie aussi les problèmes des fichiers déjà présents.
    pub fn new() -> (Self, Vec<String>) {
        Self::at(disk_dir().0)
    }

    fn at(dir: PathBuf) -> (Self, Vec<String>) {
        let known = scan(&dir);
        let mut problems = Vec::new();
        for name in known.keys() {
            match ModelId::from_name(name) {
                None => problems.push(unknown(name)),
                Some(_) => {
                    if let Err(e) = read_file(&dir.join(format!("{name}.glb"))) {
                        problems.push(format!("{name}.glb : {e}"));
                    }
                }
            }
        }
        (Self { dir, timer: 0.0, last: known.clone(), known }, problems)
    }

    pub fn update(&mut self, dt: f32) -> Vec<Change> {
        self.timer += dt;
        if self.timer < Self::INTERVAL {
            return Vec::new();
        }
        self.timer = 0.0;
        self.check()
    }

    fn check(&mut self) -> Vec<Change> {
        let now = scan(&self.dir);
        let mut changes = Vec::new();
        let names: std::collections::BTreeSet<String> = now.keys().chain(self.known.keys()).cloned().collect();
        for name in names {
            let stamp = now.get(&name);
            if stamp == self.known.get(&name) || stamp != self.last.get(&name) {
                continue; // rien de neuf, ou écriture en cours
            }
            match stamp {
                Some(s) => self.known.insert(name.clone(), *s),
                None => self.known.remove(&name),
            };
            let Some(id) = ModelId::from_name(&name) else {
                if stamp.is_some() {
                    changes.push(Change::Message(unknown(&name)));
                }
                continue;
            };
            let model = match stamp {
                Some(_) => read_file(&self.dir.join(format!("{name}.glb"))),
                None => custom(id).map(|m| m.unwrap_or_else(|| id.builtin())),
            };
            changes.push(match model {
                Err(e) => Change::Message(format!("{name}.glb : {e}")),
                Ok(_) if id.is_scenery() => {
                    Change::Message(format!("{name}.glb modifie : relance le jeu pour le voir"))
                }
                Ok(m) => {
                    let text = if stamp.is_some() {
                        format!("{name}.glb recharge ({} triangles)", m.triangle_count())
                    } else {
                        format!("{name}.glb retire : modele d'origine")
                    };
                    Change::Reload(id, Box::new(prepare(id, m)), text)
                }
            });
        }
        self.last = now;
        changes
    }
}

fn unknown(name: &str) -> String {
    format!("{name}.glb : nom inconnu, fichier ignore")
}

fn scan(dir: &Path) -> HashMap<String, Stamp> {
    let Ok(entries) = std::fs::read_dir(dir) else { return HashMap::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path.extension()?.eq_ignore_ascii_case("glb") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let name = path.file_stem()?.to_string_lossy().to_lowercase();
            Some((name, (meta.modified().ok()?, meta.len())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fastfps-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn tous_les_modeles_passent_par_blender() {
        for id in ModelId::ALL {
            let a = id.builtin();
            let b = Model::from_glb(&a.to_glb(id.name())).unwrap();
            assert_eq!(ModelId::from_name(id.name()), Some(id));
            // La pupille noire de l'œil n'émet rien : elle change de partie, pas de place.
            let whole = |m: &Model| {
                let mut all = m.body.clone();
                all.append(&m.glow, Mat4::IDENTITY);
                all.aabb()
            };
            let (x, y) = (whole(&a), whole(&b));
            assert!(x.min.distance(y.min) < 1e-3 && x.max.distance(y.max) < 1e-3, "{id:?} : {x:?} / {y:?}");
        }
    }

    #[test]
    fn les_fichiers_du_projet_sont_valides() {
        for (name, bytes) in EMBEDDED {
            assert!(ModelId::from_name(name).is_some(), "{name}.glb : nom inconnu");
            Model::from_glb(bytes).unwrap_or_else(|e| panic!("{name}.glb : {e}"));
        }
    }

    #[test]
    fn bout_du_canon_d_origine() {
        let m = muzzle(&ModelId::Weapon.builtin());
        assert!(m.distance(vec3(0.0, 0.0, -0.5)) < 0.03, "{m:?}");
    }

    #[test]
    fn la_surveillance_recharge_un_export() {
        let dir = temp_dir("surveillance");
        let (mut w, problems) = Watcher::at(dir.clone());
        assert!(problems.is_empty());
        assert!(w.check().is_empty());

        std::fs::write(dir.join("goule.glb"), ModelId::Brute.builtin().to_glb("goule")).unwrap();
        std::fs::write(dir.join("monstre.glb"), b"?").unwrap();
        std::fs::write(dir.join("brute.glb"), b"abime").unwrap();
        assert!(w.check().is_empty(), "le premier passage attend la fin de l'écriture");
        let changes = w.check();
        assert_eq!(changes.len(), 3);
        let reloads: Vec<_> = changes
            .iter()
            .filter_map(|c| match c {
                Change::Reload(id, m, _) => Some((*id, m.triangle_count())),
                Change::Message(_) => None,
            })
            .collect();
        assert_eq!(reloads.len(), 1);
        assert_eq!(reloads[0].0, ModelId::Ghoul);
        assert!(w.check().is_empty(), "un fichier inchangé n'est pas relu");
        assert_eq!(Watcher::at(dir.clone()).1.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn l_export_ne_remplace_rien() {
        let dir = temp_dir("export");
        std::fs::write(dir.join("arme.glb"), b"mon travail").unwrap();
        assert_eq!(export_builtin(&dir).unwrap(), ModelId::ALL.len() - 1);
        assert_eq!(std::fs::read(dir.join("arme.glb")).unwrap(), b"mon travail");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
