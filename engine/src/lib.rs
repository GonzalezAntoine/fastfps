//! # fastfps-engine
//!
//! Petit moteur 3D pensé pour des FPS en low-poly :
//!
//! - **app** : boucle de jeu (fenêtre winit, pas de temps fixe, trait [`Game`](app::Game)).
//! - **render** : rendu wgpu instancié, flat shading, ciel dégradé, brouillard, MSAA,
//!   lignes de debug, viewmodel (arme) et rectangles d'interface.
//! - **mesh** : génération de meshes low-poly (cube, rampe, icosphère, cylindre, cône, terrain…).
//! - **model** : modèles `.glb` (Blender) : lecture et écriture.
//! - **physics** : collisions par triangles, raycast, contrôleur de personnage FPS.
//! - **input / camera / time / transform / color / noise** : les briques utilitaires.

pub mod app;
pub mod audio;
mod bvh;
pub mod camera;
pub mod character;
pub mod color;
pub mod input;
pub mod mesh;
pub mod model;
pub mod noise;
pub mod paths;
pub mod physics;
pub mod render;
pub mod time;
pub mod transform;
pub mod ui;

pub use glam as math;
pub use winit::event::MouseButton;
pub use winit::keyboard::KeyCode;

/// Tout ce qu'il faut pour écrire un jeu : `use fastfps_engine::prelude::*;`
pub mod prelude {
    pub use crate::app::{run, Context, EngineConfig, Game};
    pub use crate::audio::{Audio, Bus, PlayParams, Sound, VoiceId};
    pub use crate::camera::Camera;
    pub use crate::color::Color;
    pub use crate::input::Input;
    pub use crate::mesh::{MeshBuilder, MeshData, Surface, Texture, Vertex};
    pub use crate::model::Model;
    pub use crate::physics::{
        Aabb, CharacterController, ColliderId, CollisionWorld, MoveEvents, MoveInput,
        MoveSettings, Ray, RayHit, Triangle,
    };
    pub use crate::render::{Environment, Frame, MeshId, PointLight, Quality, RenderStats, StaticProp};
    pub use crate::time::Time;
    pub use crate::transform::Transform;
    pub use crate::ui::{Align, Rect, Ui, UiState};
    pub use crate::{KeyCode, MouseButton};
    pub use glam::{vec2, vec3, EulerRot, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
}
