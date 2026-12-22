//! Textures de matière, calculées au démarrage (aucun fichier image) : roche, maçonnerie,
//! métal et matières organiques. Chaque pixel contient le relief (rg : normale), l'albédo (b)
//! et la rugosité (a). Toutes se répètent sans couture.

use crate::noise::hash2;

pub const SIZE: usize = 512;
pub const LAYERS: usize = 4;

/// Bruit lissé qui se répète tous les `period` carreaux.
fn noise(x: f32, y: f32, period: (i32, i32), seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let at = |dx: i32, dy: i32| {
        hash2((ix as i32 + dx).rem_euclid(period.0), (iy as i32 + dy).rem_euclid(period.1), seed)
    };
    let a = at(0, 0) + (at(1, 0) - at(0, 0)) * ux;
    let b = at(0, 1) + (at(1, 1) - at(0, 1)) * ux;
    a + (b - a) * uy
}

/// Somme d'octaves de bruit, de 0 à 1. `u`, `v` de 0 à 1 couvrent la texture.
fn fbm(u: f32, v: f32, cells: (i32, i32), octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut total) = (0.0, 0.5, 0.0);
    for o in 0..octaves {
        let p = (cells.0 << o, cells.1 << o);
        sum += amp * noise(u * p.0 as f32, v * p.1 as f32, p, seed + o);
        total += amp;
        amp *= 0.5;
    }
    sum / total
}

/// Distance aux deux germes les plus proches (cellules de Voronoï) : `f2 - f1` = 0 sur les fissures.
fn cells(u: f32, v: f32, n: i32, seed: u32) -> f32 {
    let (x, y) = (u * n as f32, v * n as f32);
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (mut f1, mut f2) = (9.0f32, 9.0f32);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (ix + dx, iy + dy);
            let (wx, wy) = (cx.rem_euclid(n), cy.rem_euclid(n));
            let px = cx as f32 + 0.1 + 0.8 * hash2(wx, wy, seed);
            let py = cy as f32 + 0.1 + 0.8 * hash2(wx, wy, seed + 1);
            let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
            if d < f1 {
                (f1, f2) = (d, f1);
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    f2 - f1
}

fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// (hauteur, albédo, rugosité) de la matière `layer` en (u, v).
fn material(layer: usize, u: f32, v: f32) -> (f32, f32, f32) {
    match layer {
        // Roche : grain et fissures
        0 => {
            let warp = fbm(u, v, (5, 5), 3, 11) * 0.09;
            let big = fbm(u, v, (4, 4), 5, 1);
            let crack = step(0.0, 0.09, cells(u + warp, v + warp, 5, 21)).min(0.35 + step(0.0, 0.06, cells(u - warp, v, 11, 31)));
            let h = big * 0.75 + crack * 0.25;
            (h, (0.28 + big * 0.62) * (0.45 + 0.55 * crack), 0.45 + big * 0.25)
        }
        // Maçonnerie : 8 rangées de pierres taillées, décalées d'une demi-pierre
        1 => {
            let warp = (fbm(u, v, (12, 12), 3, 5) - 0.5) * 0.02;
            let (x, y) = (u + warp, v + warp);
            let row = (y * 8.0).floor();
            let sx = x * 4.0 + if row as i32 % 2 == 0 { 0.0 } else { 0.5 };
            let stone = sx.floor();
            // Distances au bord de la pierre, en mètres (la texture couvre 4 m)
            let ex = (sx - stone).min(1.0 - (sx - stone));
            let fy = y * 8.0 - row;
            let ey = fy.min(1.0 - fy) * 0.5;
            let r = |s| hash2((stone as i32).rem_euclid(4), (row as i32).rem_euclid(8), s);
            let joint = step(0.008, 0.045, ex.min(ey));
            let grain = fbm(u, v, (16, 16), 5, 51);
            let chips = step(0.0, 0.05, cells(u, v, 9, 61)) * 0.25 + 0.75;
            let h = joint * (0.62 + r(7) * 0.2) + grain * 0.22 * joint;
            let albedo = (0.36 + grain * 0.36 + r(8) * 0.2) * (0.35 + 0.65 * joint) * chips;
            (h, albedo, 0.42 + grain * 0.2 + (1.0 - joint) * 0.2)
        }
        // Métal : rayures, piqûres, plaques d'usure
        2 => {
            let scratch = fbm(u, v, (3, 96), 3, 71) * 0.5 + fbm(u, v, (80, 5), 2, 81) * 0.5;
            let wear = fbm(u, v, (5, 5), 4, 91);
            let pits = step(0.18, 0.4, noise(u * 40.0, v * 40.0, (40, 40), 95));
            let h = scratch * 0.35 + wear * 0.4 + pits * 0.25;
            (h, 0.42 + wear * 0.35 + scratch * 0.12, 0.2 + wear * 0.5 + (1.0 - pits) * 0.15)
        }
        // Organique : fibres (bois, cuir, chair, os)
        _ => {
            let warp = fbm(u, v, (4, 4), 3, 101) * 0.12;
            let fiber = fbm(u + warp, v, (36, 3), 4, 111);
            let spots = fbm(u, v, (7, 7), 4, 121);
            let h = fiber * 0.7 + spots * 0.3;
            (h, 0.3 + fiber * 0.35 + spots * 0.3, 0.35 + spots * 0.35)
        }
    }
}

/// Force du relief de chaque matière.
const RELIEF: [f32; LAYERS] = [5.5, 6.0, 1.6, 2.6];

/// Une couche et tous ses niveaux de détail (RGBA8), du plus grand au plus petit.
fn layer(index: usize) -> Vec<Vec<u8>> {
    let n = SIZE;
    let texels: Vec<(f32, f32, f32)> = (0..n * n)
        .map(|i| material(index, ((i % n) as f32 + 0.5) / n as f32, ((i / n) as f32 + 0.5) / n as f32))
        .collect();
    let height = |x: usize, y: usize| texels[(y % n) * n + x % n].0;
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let mut level: Vec<u8> = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let dx = (height(x + n - 1, y) - height(x + 1, y)) * RELIEF[index];
            let dy = (height(x, y + n - 1) - height(x, y + 1)) * RELIEF[index];
            let inv = 1.0 / (dx * dx + dy * dy + 1.0).sqrt();
            let (_, albedo, rough) = texels[y * n + x];
            level.extend([byte(dx * inv * 0.5 + 0.5), byte(dy * inv * 0.5 + 0.5), byte(albedo), byte(rough)]);
        }
    }
    let mut levels = vec![level];
    let mut size = n;
    while size > 1 {
        let above = &levels[levels.len() - 1];
        let half = size / 2;
        let mut next = Vec::with_capacity(half * half * 4);
        for y in 0..half {
            for x in 0..half {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| above[((y * 2 + dy) * size + x * 2 + dx) * 4 + c] as u32;
                    next.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
                }
            }
        }
        levels.push(next);
        size = half;
    }
    levels
}

/// Toutes les couches, calculées en parallèle.
pub fn generate() -> Vec<Vec<Vec<u8>>> {
    std::thread::scope(|s| {
        let jobs: Vec<_> = (0..LAYERS).map(|i| s.spawn(move || layer(i))).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_textures_se_repetent_sans_couture() {
        for layer in 0..LAYERS {
            for i in 0..64 {
                let t = i as f32 / 64.0 + 0.003;
                let a = material(layer, 0.0, t);
                let b = material(layer, 1.0, t);
                let c = material(layer, t, 0.0);
                let d = material(layer, t, 1.0);
                assert!((a.0 - b.0).abs() < 0.02, "couche {layer}, bord vertical : {} / {}", a.0, b.0);
                assert!((c.0 - d.0).abs() < 0.02, "couche {layer}, bord horizontal : {} / {}", c.0, d.0);
            }
        }
    }

    #[test]
    fn les_niveaux_de_detail_sont_complets() {
        let levels = layer(2);
        assert_eq!(levels.len(), 10);
        for (i, l) in levels.iter().enumerate() {
            assert_eq!(l.len(), (SIZE >> i) * (SIZE >> i) * 4);
        }
    }
}
