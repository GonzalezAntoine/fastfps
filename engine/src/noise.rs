//! Bruit procédural et aléatoire déterministe (terrains, placement d'objets, variations).

use glam::Vec3;

#[inline]
fn mix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    h
}

#[inline]
fn hash_u32(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    mix32((x as u32) ^ mix32((y as u32) ^ mix32((z as u32) ^ mix32(seed))))
}

/// Valeur pseudo-aléatoire dans [0, 1) pour une case entière 2D.
pub fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    hash_u32(x, y, 0, seed) as f32 / 4_294_967_296.0
}

/// Vecteur pseudo-aléatoire dans [-1, 1]³ pour une case entière 3D.
pub fn hash3(x: i32, y: i32, z: i32, seed: u32) -> Vec3 {
    let f = |s: u32| hash_u32(x, y, z, seed.wrapping_add(s)) as f32 / 2_147_483_648.0 - 1.0;
    Vec3::new(f(0), f(0x9e37), f(0x7f4a))
}

/// Bruit de valeur 2D lissé, résultat dans [0, 1].
pub fn value_noise2(x: f32, y: f32, seed: u32) -> f32 {
    let (xf, yf) = (x.floor(), y.floor());
    let (xi, yi) = (xf as i32, yf as i32);
    let (fx, fy) = (x - xf, y - yf);
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let a = hash2(xi, yi, seed);
    let b = hash2(xi + 1, yi, seed);
    let c = hash2(xi, yi + 1, seed);
    let d = hash2(xi + 1, yi + 1, seed);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

/// Bruit fractal (plusieurs octaves), résultat approximativement dans [0, 1].
pub fn fbm2(x: f32, y: f32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for o in 0..octaves.max(1) {
        sum += amp * value_noise2(x * freq, y * freq, seed.wrapping_add(o * 1013));
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// Petit générateur pseudo-aléatoire (xorshift64*), rapide et reproductible.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1 }
    }

    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    /// Flottant dans [0, 1).
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }

    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }

    /// Entier dans [0, n).
    pub fn below(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            self.next_u32() % n
        }
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.next_f32() < p
    }

    /// Vecteur aléatoire de longueur 1.
    pub fn unit_vector(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            );
            let l = v.length_squared();
            if l > 1e-4 && l <= 1.0 {
                return v / l.sqrt();
            }
        }
    }
}
