//! Direct Rust port of `apple-like-waves/web/packages/core/src/band-layout.ts`.

use super::tuning::DEFAULT_BASE_EDGES;

/// Dynamic band layout matching the reference `BandLayout` class.
#[derive(Debug, Clone)]
pub struct BandLayout {
    pub edges: Vec<f64>,
    pub parent: Vec<usize>,
    pub bin_width: f64,
}

impl BandLayout {
    pub fn new(edges: Vec<f64>, parent: Option<Vec<usize>>, bin_width: f64) -> Self {
        let count = edges.len().saturating_sub(1);
        let parent = parent.unwrap_or_else(|| (0..count).collect());
        Self {
            edges,
            parent,
            bin_width,
        }
    }

    pub fn count(&self) -> usize {
        self.edges.len().saturating_sub(1)
    }

    pub fn centres(&self) -> Vec<f64> {
        let count = self.count();
        let mut res = Vec::with_capacity(count);
        for i in 0..count {
            res.push((self.edges[i] * self.edges[i + 1]).sqrt());
        }
        res
    }

    pub fn widths(&self) -> Vec<f64> {
        let count = self.count();
        let mut res = Vec::with_capacity(count);
        for i in 0..count {
            res.push(self.edges[i + 1] - self.edges[i]);
        }
        res
    }

    pub fn octaves(&self) -> Vec<f64> {
        let count = self.count();
        let mut res = Vec::with_capacity(count);
        for i in 0..count {
            res.push((self.edges[i + 1] / self.edges[i]).log2());
        }
        res
    }

    pub fn bin_count(&self, lo: f64, hi: f64) -> f64 {
        if self.bin_width <= 0.0 {
            return 1.0;
        }
        let first = (lo / self.bin_width).ceil();
        let last = (hi / self.bin_width).ceil();
        (last - first).max(1.0)
    }

    pub fn density_scale(&self) -> Vec<f64> {
        let count = self.count();
        let widths = self.widths();
        let mut res = Vec::with_capacity(count);
        for i in 0..count {
            let p = self.parent.get(i).copied().unwrap_or(i).clamp(0, 5);
            if self.bin_width <= 0.0 {
                let pw = DEFAULT_BASE_EDGES[p + 1] - DEFAULT_BASE_EDGES[p];
                res.push(pw / widths[i]);
            } else {
                let self_bins = self.bin_count(self.edges[i], self.edges[i + 1]);
                let parent_lo = if p == 0 {
                    self.edges[0]
                } else {
                    DEFAULT_BASE_EDGES[p]
                };
                let parent_bins = self.bin_count(parent_lo, DEFAULT_BASE_EDGES[p + 1]);
                res.push(parent_bins / self_bins);
            }
        }
        res
    }

    pub fn smooth_cal(v: &[f64], f: f64, base_edges: &[f64]) -> f64 {
        if v.len() < 6 {
            return v.first().copied().unwrap_or(0.0);
        }
        let mut anchors = [0.0f64; 6];
        for (i, anchor) in anchors.iter_mut().enumerate() {
            *anchor = ((base_edges[i] * base_edges[i + 1]).sqrt()).log2();
        }
        let x = f.max(1e-9).log2();
        if x <= anchors[0] {
            return v[0];
        }
        if x >= anchors[5] {
            return v[5];
        }
        for i in 0..5 {
            if x < anchors[i + 1] {
                let t = (x - anchors[i]) / (anchors[i + 1] - anchors[i]);
                let s = t * t * (3.0 - 2.0 * t);
                return v[i] + (v[i + 1] - v[i]) * s;
            }
        }
        v[5]
    }

    pub const fn adaptive_low_edge_ceiling() -> f64 {
        60.0
    }

    pub fn adaptive_low_edge(n: usize, floor: f64, base_edges: &[f64]) -> f64 {
        if n <= 6 || base_edges.len() < 7 {
            return floor;
        }
        let ceiling = floor.max(Self::adaptive_low_edge_ceiling());
        let mut low = floor;
        for _ in 0..8 {
            let width = (base_edges[6] / low).log2() / n as f64;
            low = ceiling.min(floor.max(base_edges[1] / 2.0f64.powf(width)));
        }
        low
    }

    pub fn make(n: usize, bin_width: f64, base_edges: &[f64], low_edge: f64) -> Self {
        let base = base_edges.to_vec();
        if n <= 6 {
            let count = base.len().saturating_sub(1);
            return Self::new(base, Some((0..count).collect()), bin_width);
        }

        let lo0 = Self::adaptive_low_edge(n, low_edge, &base)
            .max(20.0)
            .min(base[1] * 0.9);
        let mut lows = [0.0f64; 6];
        for (i, low) in lows.iter_mut().enumerate() {
            *low = if i == 0 { lo0 } else { base[i] };
        }
        let first_bin = |p: usize| (lows[p] / bin_width - 1e-9).ceil();
        let last_bin = |p: usize| (base[p + 1] / bin_width - 1e-9).ceil();

        let mut avail = [0.0f64; 6];
        let mut oct = [0.0f64; 6];
        for p in 0..6 {
            avail[p] = (last_bin(p) - first_bin(p)).max(1.0);
            oct[p] = (base[p + 1] / lows[p]).log2();
        }
        let total_oct: f64 = oct.iter().sum();
        let mut ideal = [0.0f64; 6];
        for p in 0..6 {
            ideal[p] = n as f64 * oct[p] / total_oct;
        }
        let mut alloc = [0.0f64; 6];
        let mut carry = [0.0f64; 6];
        for p in 0..6 {
            alloc[p] = ideal[p].floor().max(1.0).min(avail[p]);
            carry[p] = ideal[p] - ideal[p].floor();
        }
        let mut delta = n as i64 - alloc.iter().sum::<f64>() as i64;

        while delta > 0 {
            let mut best_candidate: Option<usize> = None;
            let mut max_carry = f64::NEG_INFINITY;
            for p in 0..6 {
                if alloc[p] < avail[p] && carry[p] > max_carry {
                    max_carry = carry[p];
                    best_candidate = Some(p);
                }
            }
            let Some(best) = best_candidate else { break };
            alloc[best] += 1.0;
            carry[best] -= 1.0;
            delta -= 1;
        }

        while delta < 0 {
            let mut best_candidate: Option<usize> = None;
            let mut min_carry = f64::INFINITY;
            for p in 0..6 {
                if alloc[p] > 1.0 && carry[p] < min_carry {
                    min_carry = carry[p];
                    best_candidate = Some(p);
                }
            }
            let Some(best) = best_candidate else { break };
            alloc[best] -= 1.0;
            carry[best] += 1.0;
            delta += 1;
        }

        while delta > 0 {
            let mut best_candidate: Option<usize> = None;
            let mut min_ratio = f64::INFINITY;
            for p in 0..6 {
                let ratio = oct[p] / alloc[p];
                if ratio < min_ratio {
                    min_ratio = ratio;
                    best_candidate = Some(p);
                }
            }
            let Some(best) = best_candidate else { break };
            alloc[best] += 1.0;
            delta -= 1;
        }

        let mut edges: Vec<f64> = Vec::with_capacity(n + 1);
        let mut parent: Vec<usize> = Vec::with_capacity(n);

        for p in 0..6 {
            let lo = lows[p];
            let hi = base[p + 1];
            let b0 = first_bin(p);
            let b1 = last_bin(p);
            let m = alloc[p]
                .min((b1 - b0).max(1.0))
                .max(1.0)
                .floor() as usize;
            let m = m.max(1);

            let mut bounds = Vec::with_capacity(m + 1);
            bounds.push(b0);
            for j in 1..m {
                let hz = lo * (hi / lo).powf(j as f64 / m as f64);
                let mut b = (hz / bin_width - 1e-9).ceil();
                let last_bound = *bounds.last().unwrap_or(&b0);
                b = b.max(last_bound + 1.0);
                b = b.min(b1 - (m - j) as f64);
                bounds.push(b);
            }
            bounds.push(b1);

            for (j, bound) in bounds.iter().take(m).enumerate() {
                let e = if j == 0 { lo } else { *bound * bin_width };
                edges.push(e.clamp(lo, hi));
                parent.push(p);
            }
        }
        edges.push(base[6]);

        Self::new(edges, Some(parent), bin_width)
    }

    pub fn is_whole_parent_band(&self, index: usize, base_edges: &[f64]) -> bool {
        if index >= self.parent.len() {
            return false;
        }
        let p = self.parent[index].clamp(0, 5);
        (self.edges[index] - base_edges[p]).abs() < 0.01
            && (self.edges[index + 1] - base_edges[p + 1]).abs() < 0.01
    }
}
