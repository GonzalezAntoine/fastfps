use glam::{Mat4, Quat, Vec3};

use crate::physics::Ray;

/// Caméra FPS (yaw / pitch). Avec `yaw = 0` et `pitch = 0`, elle regarde vers -Z.
/// Repère main droite, Y vers le haut.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub position: Vec3,
    /// Rotation horizontale (radians), positive vers la droite.
    pub yaw: f32,
    /// Rotation verticale (radians), positive vers le haut.
    pub pitch: f32,
    /// Inclinaison latérale (radians), positive = tête penchée à gauche. Effet visuel (wall run).
    pub roll: f32,
    /// Champ de vision vertical (radians).
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 2.0, 5.0),
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            fov_y: 75f32.to_radians(),
            near: 0.05,
            far: 600.0,
        }
    }
}

impl Camera {
    const MAX_PITCH: f32 = 89.0 * std::f32::consts::PI / 180.0;

    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(sy * cp, sp, -cy * cp)
    }

    /// Direction avant projetée sur le sol (pour les déplacements).
    pub fn flat_forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Vec3::new(sy, 0.0, -cy)
    }

    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Vec3::new(cy, 0.0, sy)
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward())
    }

    /// Tourne la caméra (radians). Le pitch est borné à ±89°.
    pub fn rotate(&mut self, delta_yaw: f32, delta_pitch: f32) {
        self.yaw = (self.yaw + delta_yaw).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + delta_pitch).clamp(-Self::MAX_PITCH, Self::MAX_PITCH);
    }

    /// Orientation de la caméra dans le monde.
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(-self.yaw) * Quat::from_rotation_x(self.pitch) * Quat::from_rotation_z(self.roll)
    }

    /// Matrice monde de la caméra : pratique pour attacher une arme (viewmodel).
    pub fn world_matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rotation(), self.position)
    }

    pub fn view(&self) -> Mat4 {
        if self.roll == 0.0 {
            Mat4::look_to_rh(self.position, self.forward(), Vec3::Y)
        } else {
            self.world_matrix().inverse()
        }
    }

    pub fn projection(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(self.fov_y, aspect.max(1e-3), self.near, self.far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// Rayon partant de l'œil dans la direction du regard (pour tirer).
    pub fn ray(&self) -> Ray {
        Ray::new(self.position, self.forward())
    }
}
