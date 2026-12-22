//! Arbre de boîtes englobantes (BVH) : trouve vite les objets proches d'une boîte ou d'un rayon.
//! Sert deux fois dans les collisions : pour les triangles d'un objet, et pour les objets du monde.

use glam::Vec3;

use crate::physics::{Aabb, Ray};

const LEAF_SIZE: usize = 4;
/// Suffisant pour des milliards d'éléments : l'arbre est équilibré par construction.
const STACK: usize = 64;

#[derive(Clone, Copy)]
struct Node {
    aabb: Aabb,
    /// Feuille : premier élément dans `order`. Sinon : enfant gauche (le droit est le suivant).
    first: u32,
    /// 0 pour un nœud interne.
    count: u32,
}

#[derive(Default, Clone)]
pub(crate) struct Bvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
}

impl Bvh {
    pub fn build(boxes: &[Aabb]) -> Self {
        let mut bvh = Bvh { nodes: Vec::with_capacity(boxes.len()), order: (0..boxes.len() as u32).collect() };
        if boxes.is_empty() {
            return bvh;
        }
        bvh.nodes.push(Node { aabb: Aabb::EMPTY, first: 0, count: boxes.len() as u32 });
        let mut todo = vec![0usize];
        while let Some(i) = todo.pop() {
            let Node { first, count, .. } = bvh.nodes[i];
            let range = first as usize..(first + count) as usize;
            let items = &mut bvh.order[range];
            bvh.nodes[i].aabb = items.iter().fold(Aabb::EMPTY, |a, &k| a.union(&boxes[k as usize]));
            if items.len() <= LEAF_SIZE {
                continue;
            }
            // Coupe au milieu des éléments, sur l'axe où ils sont le plus étalés.
            let spread = Aabb::from_points(items.iter().map(|&k| boxes[k as usize].center()));
            let axis = longest_axis(spread.max - spread.min);
            let half = items.len() / 2;
            items.select_nth_unstable_by(half, |&a, &b| {
                boxes[a as usize].center()[axis].total_cmp(&boxes[b as usize].center()[axis])
            });
            let left = bvh.nodes.len() as u32;
            bvh.nodes.push(Node { aabb: Aabb::EMPTY, first, count: half as u32 });
            bvh.nodes.push(Node { aabb: Aabb::EMPTY, first: first + half as u32, count: count - half as u32 });
            bvh.nodes[i].first = left;
            bvh.nodes[i].count = 0;
            todo.extend([left as usize, left as usize + 1]);
        }
        bvh
    }

    /// Met à jour les boîtes sans refaire l'arbre (objet déplacé, même nombre d'éléments).
    pub fn refit(&mut self, boxes: &[Aabb]) {
        for i in (0..self.nodes.len()).rev() {
            let Node { first, count, .. } = self.nodes[i];
            self.nodes[i].aabb = if count > 0 {
                self.order[first as usize..(first + count) as usize]
                    .iter()
                    .fold(Aabb::EMPTY, |a, &k| a.union(&boxes[k as usize]))
            } else {
                self.nodes[first as usize].aabb.union(&self.nodes[first as usize + 1].aabb)
            };
        }
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Appelle `f` pour chaque élément d'une feuille qui touche `aabb` (à vérifier un par un).
    /// S'arrête dès que `f` renvoie `false`.
    pub fn query(&self, aabb: &Aabb, mut f: impl FnMut(u32) -> bool) -> bool {
        if self.nodes.is_empty() {
            return true;
        }
        let mut stack = [0u32; STACK];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            if !node.aabb.intersects(aabb) {
                continue;
            }
            if node.count > 0 {
                for &k in &self.order[node.first as usize..(node.first + node.count) as usize] {
                    if !f(k) {
                        return false;
                    }
                }
            } else {
                stack[top] = node.first + 1;
                stack[top + 1] = node.first;
                top += 2;
            }
        }
        true
    }

    /// Parcourt les éléments le long du rayon, du plus proche au plus loin (à peu près).
    /// `f` reçoit la distance limite et renvoie la nouvelle (plus courte s'il y a un impact).
    pub fn raycast(&self, ray: &Ray, mut limit: f32, mut f: impl FnMut(u32, f32) -> f32) -> f32 {
        let Some(root) = self.nodes.first().and_then(|n| n.aabb.ray_hit(ray, limit)) else { return limit };
        let mut stack = [(0u32, 0.0f32); STACK];
        stack[0] = (0, root);
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let (i, enter) = stack[top];
            if enter > limit {
                continue;
            }
            let node = &self.nodes[i as usize];
            if node.count > 0 {
                for &k in &self.order[node.first as usize..(node.first + node.count) as usize] {
                    limit = f(k, limit);
                }
                continue;
            }
            let hit = |k: u32| self.nodes[k as usize].aabb.ray_hit(ray, limit).map(|t| (k, t));
            match (hit(node.first), hit(node.first + 1)) {
                (Some(a), Some(b)) => {
                    let (near, far) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                    stack[top] = far;
                    stack[top + 1] = near;
                    top += 2;
                }
                (Some(a), None) | (None, Some(a)) => {
                    stack[top] = a;
                    top += 1;
                }
                (None, None) => {}
            }
        }
        limit
    }
}

fn longest_axis(v: Vec3) -> usize {
    if v.x >= v.y && v.x >= v.z {
        0
    } else if v.y >= v.z {
        1
    } else {
        2
    }
}
