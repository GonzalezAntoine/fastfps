# FastFPS

Un petit moteur de jeu en Rust pensé pour les **FPS en low-poly**, avec une démo jouable.

- `engine/` : le moteur (`fastfps-engine`) — wgpu + winit + glam
- `game/` : le jeu (`fastfps`) : arène, six parcours chronométrés (« Les Stations »), mode Horde, éditeur de cartes

## Prérequis (Windows)

Rust sur Windows utilise par défaut le linker de Microsoft. Dans **Visual Studio Installer**,
modifie Visual Studio 2022 et coche la charge de travail **« Développement Desktop en C++ »**
(elle installe MSVC et le Windows SDK). Ensuite :

```powershell
cargo run --release -p fastfps
```

> Lance la compilation depuis PowerShell : dans Git Bash, la commande `link` de Git masque
> celle de MSVC et l'édition de liens échoue.

## Builds à distribuer

| Plateforme | Commande | Résultat |
|---|---|---|
| Windows (sur un PC Windows) | `.\scripts\build-windows.ps1` | `dist\FastFPS-<version>-windows-x64.zip` |
| macOS (sur un Mac) | `bash scripts/build-macos.sh` | `dist/FastFPS-<version>-macos.dmg` (Intel + Apple Silicon) |
| Les deux, dans le cloud | GitHub Actions (`.github/workflows/builds.yml`) | fichiers téléchargeables, ou Release GitHub |

Un build macOS ne peut pas être produit depuis Windows (il faut les outils d'Apple). Le plus simple :
pousser le projet sur GitHub, puis **Actions > Builds > Run workflow** ; les machines Windows et macOS
de GitHub fabriquent les deux paquets. Pousser un tag `v0.1.0` crée en plus une page de Release
avec les deux fichiers.

Le jeu n'est pas signé : Windows (SmartScreen) et macOS (Gatekeeper) affichent un avertissement
au premier lancement — la marche à suivre est dans `packaging/LISEZMOI.txt`, livré avec le jeu.
Les réglages et captures sont dans `%APPDATA%\FastFPS` (Windows) ou
`~/Library/Application Support/FastFPS` (macOS).

## Commandes de la démo

Toutes modifiables dans **Paramètres > Touches** (clic sur une touche, puis appuie sur la nouvelle).

| Action | Touche par défaut |
|---|---|
| Se déplacer | Z Q S D |
| Sauter / double saut / wall jump | Espace |
| Sprint | Maj gauche |
| Accroupi / glissade | Ctrl gauche |
| Dash | E |
| Flash | F |
| Tirer | Clic gauche |
| Menu pause | Échap |
| Debug des collisions | F3 |
| Plein écran | F11 |
| Capture d'écran (.bmp) | F12 |

Les touches sont **physiques** : le code écrit `KeyCode::KeyW`, ce qui correspond au Z d'un clavier AZERTY.
Le menu affiche le vrai nom des touches (disposition AZERTY détectée automatiquement).

## Ambiance : « Sous l'éclipse »

Univers dark fantasy original : une cour de château en ruine sous un soleil noir.
- **Ciel** : éclipse (disque noir + couronne incandescente), nuages qui tournent en spirale
  autour du soleil, éclairs lointains, brume basse. Chaque lieu a sa lumière : voir `Mood` (`game/src/level.rs`).
- **Décor** : remparts crénelés, colonnes gothiques brisées, caisses cerclées de fer, autel,
  monolithes d'obsidienne, arbres morts, pieux, os, squelettes géants, épées colossales plantées
  dans les collines, bassins de lave, braseros — tout est dans `game/src/models.rs`.
- **Lumières** : flammes vacillantes, lave, runes des tremplins, yeux, éclair du canon.
- **Arme** : canon à main à double canon, runes rougeoyantes, tenu par un gantelet d'armure.
- **Cibles** : yeux démoniaques qui suivent le joueur du regard.
- Braises flottantes (selon « Détails du décor »), vignette rouge sombre, menus noir / os / sang.

## Mode Horde (survie)

Menu **Horde (survie)** : l'arène est envahie par vagues de démons qui surgissent des brèches
des remparts. Chaque vague est plus nombreuse ; entre deux vagues, quelques secondes de répit.

| Démon | Comportement |
|---|---|
| Goule | rapide, fonce sur le joueur et griffe au contact |
| Œil volant (dès la vague 2) | garde ses distances et crache des boules de feu |
| Brute (dès la vague 3) | lente et résistante, frappe fort et projette le joueur |

- **100 points de vie** ; les démons abattus lâchent parfois une **âme** qui soigne.
  Tomber hors de l'arène coûte 25 PV.
- Score (points du démon × numéro de vague), records de vague / score / démons tués (`horde.cfg`).
- **R** pour recommencer, écran de fin avec les records.

## Les Stations : six parcours chronométrés

Menu **Les Stations (parcours)**. Le but : détruire toutes les cibles, le plus vite possible.

| Station | Difficulté | Ce qu'elle pousse à bout |
|---|---|---|
| 1. Le Calvaire | 1/6 | toutes les mécaniques, une par une |
| 2. La Gorge | 3/6 | wall runs et wall jumps enchaînés, avec des lames sur les murs |
| 3. Les Âmes | 4/6 | dash, flash et double saut en plein vide, rechargés par les âmes |
| 4. L'Horloge | 4/6 | plateformes mobiles, dalles qui s'effondrent, lames : le rythme |
| 5. L'Abîme | 5/6 | la vitesse : pentes en glissade, tunnel, tremplins, grands sauts |
| 6. L'Ascension | 6/6 | tout à la fois, vers le haut |

- **Âme** (orbe bleue) : rend le dash, le flash et le double saut ; revient après 3 s.
- **Plateforme mobile** : elle transporte le joueur, et sauter garde son élan.
- **Dalle fragile** : tient 0,55 s après le premier contact, revient 2,6 s plus tard.
- **Lame** : mortelle ; sa ligne lumineuse montre son trajet.
- **Checkpoint verrouillé** : s'il reste une cible dans la section, le brasero ne s'allume pas ;
  se laisser tomber y ramène.
- **Médailles** bronze, argent, or et éclipse, selon le temps.
- **Fantôme** : la meilleure course est rejouée à côté du joueur (Paramètres > Graphismes).
- **Guide** : après trois morts dans la même section, des lueurs montrent le chemin
  (elles suivent le réglage « Astuces des parcours »).

Les parcours sont décrits section par section dans `game/src/campaign.rs`, les mécanismes dans
`game/src/traps.rs`. Un bot chercheur (`game/src/solver.rs`) explore chaque section avec la vraie
physique et vérifie qu'elle est faisable, que chaque cible est visible depuis le chemin, et que la
mécanique prévue est indispensable : sans elle, il ne doit pas trouver de passage.

### « Le Calvaire »

Parcours de ruines flottantes au-dessus d'une mer de lave.
Le but : détruire les **8 cibles**, cachées dans des reliquaires visibles seulement depuis un
endroit difficile d'accès (et l'arme a une portée limitée en défi). Chaque section exige une mécanique :

| Section | Mécanique |
|---|---|
| Départ | escalade de la tour |
| Les brèches | sauts, double saut, dash vers une plateforme latérale |
| Le couloir | wall run + wall jumps au-dessus du vide |
| La cheminée | wall jumps enchaînés sur 9 m |
| La crypte | flash à travers un mur (aucune porte) |
| Le tunnel | glissade sous un plafond bas ; une cible est **sous** une plateforme |
| La flèche | tremplin, escalade, puis un pilier isolé (double saut + dash) |

**Speedrun** : chrono au premier mouvement (compté à pas fixe, indépendant des FPS),
temps intermédiaire à chaque cible comparé au record (vert / rouge, doré = meilleur segment),
checkpoints (braseros) et compteur de morts, **R** pour recommencer instantanément,
écran de fin avec classement, et écran **Records** : top 10 daté, détail du record,
temps idéal (somme des meilleurs segments). Sauvegardé dans `records.cfg` (`records_station_N.cfg` pour les suivantes).

Le niveau est vérifié par des tests : des bots jouent chaque section avec la vraie physique
(`cargo test -p fastfps`) — si une modification rend un passage impossible, un test échoue.

## Éditeur de cartes

Menu **Mes cartes (éditeur)** : créer, éditer, jouer ou supprimer ses cartes. Les cartes
suivent les règles du défi (détruire toutes les cibles, chrono, splits, records propres à chaque carte).

| Action | Touche |
|---|---|
| Voler | touches de déplacement, Saut = monter, Accroupi = descendre, Sprint = vite |
| Poser l'objet (aperçu vert) | Clic gauche |
| Supprimer l'objet visé (rouge) | Clic droit |
| Copier l'objet visé | Clic molette |
| Changer d'objet | Molette |
| Tourner | R |
| Annuler | Retour arrière |
| Tester la carte (Échap pour revenir) | F5 |
| Panneau d'outils (taille, matériau, grille, sauvegarde) | Tab ou Échap |

Objets : bloc / mur (taille libre), rampe, pilier, **lave** (mortelle), cible, reliquaire,
tremplin, checkpoint, point de départ. Les objets se posent contre la surface visée et
s'alignent sur la grille (0,25 à 2 m). Les cartes sont des fichiers texte dans
`%APPDATA%\FastFPS\maps` (Windows) ou `~/Library/Application Support/FastFPS/maps` (macOS) :
on peut les partager en copiant le fichier `.map`.

Le jeu s'ouvre en plein écran (sans bordure) ; F11 ou Paramètres > Graphismes pour le mode fenêtré.
Pour l'ouvrir sur un autre écran : `cargo run --release -p fastfps -- --ecran 2` (1 = écran principal).

## Modèles Blender

Les modèles du jeu peuvent être remplacés par des fichiers `.glb` faits dans Blender.

1. **Partir d'un modèle d'origine** (recommandé : la taille et le sens sont déjà bons) :

   ```powershell
   cargo run --release -p fastfps -- --exporter-modeles
   ```

   Les 12 modèles sont écrits dans `modeles-origine/` (un fichier existant n'est jamais remplacé).
   Dans Blender : **File > Import > glTF 2.0**.
2. **Exporter** avec **File > Export > glTF 2.0** (format `.glb`), dans `game/assets/models/`,
   avec l'un des noms ci-dessous.
3. **Voir le résultat** : si le jeu tourne, l'arme, les démons et l'âme changent aussitôt.
   Le décor demande de relancer le jeu, car il sert aussi aux collisions.

| Fichier | Modèle | Origine (0, 0, 0) |
|---|---|---|
| `arme.glb` | canon à main ; le tir part du point le plus en avant | milieu du boîtier |
| `gantelet.glb` | main et avant-bras | la même que l'arme |
| `goule.glb`, `brute.glb` | démons au sol (environ 1,7 m et 2,8 m) | entre les pieds |
| `oeil.glb` | cible et démon volant ; l'iris (lumineux) est teinté par le jeu | centre |
| `ame.glb` | âme qui soigne ; teintée en rouge par le jeu | centre |
| `caisse.glb` | caisse de 1,6 m | centre |
| `rempart.glb`, `brasero.glb`, `tremplin.glb`, `reliquaire.glb`, `epee.glb` | décor | comme l'original |

À savoir :
- **Sens** : 1 unité = 1 m, et l'avant est vers **+Y** dans Blender (vers -Y pour l'œil et le reliquaire).
- **Couleurs** : le « Base Color » du matériau, les couleurs de sommets ou une texture. Il y a une seule
  couleur par face : une palette rend bien, une texture détaillée non.
- **Lumière** : un matériau avec une « Emission » brille dans le noir (yeux, runes).
- **Faces invisibles** : elles sont à l'envers. En mode édition : tout sélectionner, puis Maj+N.
- **Squelette** : le modèle est figé, les animations ne sont pas lues. Pour garder la pose, décoche
  « Use Rest Position Armature » à l'export.
- La zone où l'on touche les démons ne change pas avec leur modèle.
- La compression Draco n'est pas prise en charge (elle est désactivée par défaut).

Les fichiers de `game/assets/models/` sont intégrés à l'exécutable à la compilation : rien à livrer
à côté. Avec le jeu installé, on peut aussi poser des `.glb` dans `%APPDATA%\FastFPS\models`
(Windows) ou `~/Library/Application Support/FastFPS/models` (macOS).

## Mécaniques de déplacement

- **Glissade** : en courant vite, appuie sur Accroupi → boost de vitesse, accélère dans les descentes.
  Sauter pendant une glissade garde toute la vitesse. Le boost s'arrête à 16 m/s : au-delà, il faut une pente.
- **Double saut** : un saut supplémentaire en l'air, qui permet aussi de changer de direction.
- **Wall run** : saute contre un mur en courant le long → tu cours dessus (gravité réduite, ~1,6 s).
- **Wall jump** : Sauter contre un mur repousse vers l'extérieur. Pas deux fois de suite sur le même
  mur, mais on peut enchaîner entre deux murs face à face (la « cheminée »).
- **Escalade** : en l'air, pousse vers un rebord à portée de main → tu te hisses dessus.
- **Dash** (2 charges, 1,6 s de recharge) : bond rapide dans la direction du déplacement.
- **Flash** (6 s de recharge) : téléportation instantanée de 7,5 m, façon League of Legends :
  traverse les murs fins, mais n'atterrit jamais dans un obstacle.
- **Tremplins** (disques bleus) : projettent en l'air.

La zone de parkour est autour de l'arène : couloir de wall run au nord, cheminée à wall jump
à l'est, tour d'escalade et tremplin à l'ouest. Des cibles attendent en haut de chaque parcours.

Les réglages (vitesse, hauteur de saut, durée du wall run…) sont dans `MoveSettings`
(`engine/src/character.rs`), les capacités (dash, flash) en haut de `game/src/main.rs`.

## Paramètres

Menu **Paramètres** (sauvegardé dans `settings.cfg`) :
- **Souris** : sensibilité, inversion de l'axe vertical, taille et couleur du réticule (avec aperçu) ;
- **Touches** : réassignation de toutes les actions (clavier ou boutons de souris) ;
- **Graphismes** : champ de vision, anti-aliasing (MSAA), distance d'affichage, détails du décor
  (herbe, nuages), plein écran, arme, balancement de la vue, FOV dynamique, inclinaison en wall run,
  astuces et fantôme des parcours ;
- **Performances** : VSync, limite d'images par seconde, qualité graphique (Bas, Moyen, Haut, Ultra),
  ombres, échelle de rendu, occlusion ambiante, halo et rayons de lumière, affichage des FPS et de la vitesse,
  statistiques de rendu en direct ;
- **Son** : volume général, effets, ambiance, interface, et coupure du son quand la fenêtre
  n'a pas le focus.

## Son

Bruitages (tir, impacts, pas, glissade, dash, flash, démons, menus…) spatialisés en 3D :
un son à gauche s'entend à gauche et s'atténue avec la distance. L'ambiance de l'éclipse
(drone grave, vent, grondements) est générée par le jeu au démarrage, en boucle.

Les bruitages viennent des packs **Kenney** (Sci-fi Sounds, Interface Sounds, RPG Audio —
[kenney.nl](https://www.kenney.nl), licence **CC0**, domaine public). Ils sont dans
`game/assets/sounds/` et intégrés dans l'exécutable : rien à livrer à côté.
Menu **Crédits** : la liste complète (wgpu / winit / glam / gltf, cpal / lewton, Kenney).

## Ce que fait le moteur

**Boucle de jeu** (`app.rs`) — trait `Game` avec `init`, `update` (une fois par image),
`fixed_update` (60 Hz fixes, pour la physique) et `render`. Interpolation entre les pas fixes
(`ctx.time().alpha()`) pour un affichage fluide quel que soit le taux d'images.

**Rendu** (`render/`)
- facettes low-poly et matières réalistes : rugosité, métal et relief (roche, maçonnerie, métal,
  matière organique, lave) à partir de textures générées au démarrage, reflets GGX ;
- **ombres** du soleil en trois cascades (16, 48 et 130 m) ; les lointaines sont redessinées une image sur deux ;
- rendu **HDR** : occlusion ambiante, halo (bloom), rayons de lumière, étalonnage et courbe ACES ;
- ciel d'éclipse avec nuages procéduraux ; brouillard et brume basse de la même couleur que l'horizon ;
- **décor gardé en mémoire** (`Context::set_static_scene`) et trié une seule fois ; tous les meshes dans
  un buffer commun ; instanciation automatique, tri par champ de vision et par taille à l'écran ;
- MSAA x1 à x8 selon la carte, échelle de rendu réglable (l'interface reste nette) ;
- arme en main dessinée dans sa propre tranche de profondeur : elle ne traverse jamais les murs ;
- jusqu'à 24 lumières ponctuelles, lignes 3D, rectangles et dégradés 2D, capture d'écran en BMP ;
- texte (police pixel intégrée) et widgets d'interface (`ui.rs` : boutons, curseurs, interrupteurs, listes) ;
- VSync, MSAA et limite de FPS modifiables en jeu.

**Meshes** (`mesh.rs`) — `cuboid`, `plane`, `ramp`, `icosphere`, `cylinder`, `cone`, `terrain`
(à partir d'une fonction de hauteur), `jittered` (rochers), `MeshBuilder` pour composer des modèles.

**Modèles** (`model.rs`) — lecture et écriture de `.glb` (glTF 2.0) : matériaux, couleurs de sommets,
textures, émission, squelette figé dans sa pose.

**Physique** (`physics.rs`)
- `CollisionWorld` : colliders en triangles (le mesh visuel sert de collision), arbres de boîtes (BVH)
  à deux niveaux, colliders déplaçables, raycast avec donnée `user` ;
- `CharacterController` (`character.rs`) : capsule, accélération et friction façon Quake,
  sprint, saut avec *coyote time*, double saut, accroupi, glissade, wall run, wall jump,
  escalade de rebords, dash, blink ; pentes praticables, collage au sol en descente.
  Tests automatiques : `cargo test -p fastfps-engine`.

**Audio** (`audio.rs`) — sortie via cpal, décodage OGG Vorbis (lewton), mixeur 64 voix
avec rééchantillonnage, hauteur variable, boucles, sons positionnés en 3D (panoramique +
atténuation), trois bus de volume (effets, ambiance, interface), limiteur doux.

**Utilitaires** — `Input` (clavier/souris, capture du curseur), `Camera` FPS, `Transform`,
`Color` (saisie en hex sRGB), `noise` (bruit fractal, RNG déterministe).

## Exemple minimal

```rust
use fastfps_engine::prelude::*;

struct MonJeu { cube: MeshId }

impl Game for MonJeu {
    fn init(ctx: &mut Context) -> Self {
        let cube = ctx.create_mesh(&MeshData::cuboid(Vec3::ONE, Color::hex(0xff8a3d)));
        MonJeu { cube }
    }

    fn render(&mut self, ctx: &mut Context, frame: &mut Frame) {
        let t = ctx.time().elapsed();
        frame.camera.position = vec3(0.0, 1.0, 4.0);
        frame.draw(self.cube, Transform::IDENTITY.with_yaw(t), Color::WHITE);
    }
}

fn main() {
    fastfps_engine::app::run::<MonJeu>(EngineConfig::default()).unwrap();
}
```

## Pistes pour la suite

Animations des modèles, escaliers (step-up), musique, nouvelles armes, support manette,
âmes, plateformes mobiles et lames dans l'éditeur de cartes.

## Captures automatiques (développement)

`FASTFPS_SCREENSHOT=chemin.bmp` lance le jeu en fenêtre, prend une capture puis quitte.
`FASTFPS_VIEW` choisit l'écran (`menu`, `settings:N`, `game`, `challenge`, `records`, `results`,
`maps`, `credits`, `editor`, `horde`, `horde:show`, `horde:over`, `stations`,
`station:N[:checkpoint,yaw,pitch]`…) et `FASTFPS_SHOT_AT` le moment de la capture en secondes (2,5 par défaut).
`FASTFPS_SET="shadows=0;msaa=1"` essaie des réglages sans les enregistrer, et `FASTFPS_BENCH=1` écrit
les mesures (FPS, temps d'image, processeur, appels de dessin) à côté de la capture.

Compiler vite pendant le développement : `cargo build --profile essai -p fastfps`.
