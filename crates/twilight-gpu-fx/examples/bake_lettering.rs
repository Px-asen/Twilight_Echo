//! Bakes the welcome lettering. Monoline script is one round nib dragged along a centre line, so
//! a transparent PNG of it can be turned back into those centre lines: the mask is cleaned,
//! thinned to its skeleton, read as a graph and walked in writing order. The result redraws
//! crisply at any size and can be written stroke by stroke.
//!
//! cargo run -p twilight-gpu-fx --example bake_lettering --release -- \
//!     resources/welcome/lettering-source.png resources/welcome/lettering.json [preview-dir]

use image::{Rgba, RgbaImage};
use std::fmt::Write as _;

/// Ring order N, NE, E, SE, S, SW, W, NW.
const RING: [(i32, i32); 8] = [(0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1)];

struct Grid {
    w: usize,
    h: usize,
    v: Vec<bool>,
}

impl Grid {
    fn at(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h && self.v[y as usize * self.w + x as usize]
    }
    fn xy(&self, i: usize) -> (i32, i32) {
        ((i % self.w) as i32, (i / self.w) as i32)
    }
    fn neighbours(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let (x, y) = self.xy(i);
        RING.iter().filter_map(move |&(dx, dy)| self.at(x + dx, y + dy).then(|| (y + dy) as usize * self.w + (x + dx) as usize))
    }
    fn degree(&self, i: usize) -> usize {
        self.neighbours(i).count()
    }
}

fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.; src.len()];
        let (n, m) = if horizontal { (h, w) } else { (w, h) };
        for line in 0..n {
            let at = |k: usize| if horizontal { line * w + k } else { k * w + line };
            for k in 0..m {
                let (a, b) = (k.saturating_sub(r), (k + r).min(m - 1));
                let sum: f32 = (a..=b).map(|j| src[at(j)]).sum();
                out[at(k)] = sum / (b - a + 1) as f32;
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

/// Labels connected components; `eight` picks 8- over 4-connectivity.
fn components(g: &Grid, value: bool, eight: bool) -> Vec<Vec<usize>> {
    let mut seen = vec![false; g.v.len()];
    let mut out = Vec::new();
    let steps: &[(i32, i32)] = if eight { &RING } else { &[(0, -1), (1, 0), (0, 1), (-1, 0)] };
    for start in 0..g.v.len() {
        if seen[start] || g.v[start] != value {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut members = Vec::new();
        while let Some(i) = stack.pop() {
            members.push(i);
            let (x, y) = g.xy(i);
            for &(dx, dy) in steps {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx as usize >= g.w || ny as usize >= g.h {
                    continue;
                }
                let j = ny as usize * g.w + nx as usize;
                if !seen[j] && g.v[j] == value {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        out.push(members);
    }
    out
}

fn dt1d(f: &[f64]) -> Vec<f64> {
    let n = f.len();
    let (mut v, mut z, mut d) = (vec![0usize; n], vec![0f64; n + 1], vec![0f64; n]);
    let mut k = 0usize;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let s = |p: usize| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2. * q as f64 - 2. * p as f64);
        let mut sk = s(v[k]);
        while sk <= z[k] {
            k -= 1;
            sk = s(v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = sk;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, out) in d.iter_mut().enumerate() {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let dq = q as f64 - v[k] as f64;
        *out = dq * dq + f[v[k]];
    }
    d
}

/// Exact Euclidean distance from every inside pixel to the outside.
fn distance(g: &Grid) -> Vec<f32> {
    let (w, h) = (g.w, g.h);
    let mut f: Vec<f64> = g.v.iter().map(|&m| if m { 1e12 } else { 0. }).collect();
    for x in 0..w {
        let col: Vec<f64> = (0..h).map(|y| f[y * w + x]).collect();
        for (y, v) in dt1d(&col).into_iter().enumerate() {
            f[y * w + x] = v;
        }
    }
    for y in 0..h {
        let row = dt1d(&f[y * w..(y + 1) * w]);
        f[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    f.into_iter().map(|v| v.sqrt() as f32).collect()
}

fn zhang_suen(g: &mut Grid) {
    loop {
        let mut changed = false;
        for step in 0..2 {
            let mut kill = Vec::new();
            for i in 0..g.v.len() {
                if !g.v[i] {
                    continue;
                }
                let (x, y) = g.xy(i);
                let p: Vec<bool> = RING.iter().map(|&(dx, dy)| g.at(x + dx, y + dy)).collect();
                let b = p.iter().filter(|&&v| v).count();
                if !(2..=6).contains(&b) {
                    continue;
                }
                let a = (0..8).filter(|&k| !p[k] && p[(k + 1) % 8]).count();
                if a != 1 {
                    continue;
                }
                let (n, e, s, w) = (p[0], p[2], p[4], p[6]);
                let keep = if step == 0 { (n && e && s) || (e && s && w) } else { (n && e && w) || (n && s && w) };
                if !keep {
                    kill.push(i);
                }
            }
            for i in kill {
                g.v[i] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Zhang-Suen leaves staircase corners two pixels thick. A pixel whose neighbours already touch
    // each other carries no connection of its own.
    loop {
        let mut changed = false;
        for i in 0..g.v.len() {
            if !g.v[i] {
                continue;
            }
            let (x, y) = g.xy(i);
            let p: Vec<bool> = RING.iter().map(|&(dx, dy)| g.at(x + dx, y + dy)).collect();
            let set: Vec<usize> = (0..8).filter(|&k| p[k]).collect();
            if set.len() < 2 {
                continue;
            }
            let touches = |a: usize, b: usize| {
                let d = (a as i32 - b as i32).rem_euclid(8).min((b as i32 - a as i32).rem_euclid(8));
                d == 1 || (d == 2 && a % 2 == 0 && b % 2 == 0)
            };
            let mut parent: Vec<usize> = (0..set.len()).collect();
            fn root(p: &mut [usize], mut i: usize) -> usize {
                while p[i] != i {
                    p[i] = p[p[i]];
                    i = p[i];
                }
                i
            }
            for a in 0..set.len() {
                for b in a + 1..set.len() {
                    if touches(set[a], set[b]) {
                        let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                        parent[ra] = rb;
                    }
                }
            }
            let groups = (0..set.len()).filter(|&k| root(&mut parent, k) == k).count();
            if groups == 1 && set.len() <= 3 {
                g.v[i] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

#[derive(Clone)]
struct Edge {
    a: usize,
    b: usize,
    pts: Vec<[f32; 2]>,
    alive: bool,
}

fn length(pts: &[[f32; 2]]) -> f32 {
    pts.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum()
}

fn norm(v: [f32; 2]) -> [f32; 2] {
    let l = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l]
}

/// Direction leaving `pts[0]`, read over `reach` pixels so pixel steps do not decide it.
fn heading(pts: &[[f32; 2]], reach: f32) -> [f32; 2] {
    let mut run = 0.;
    for w in pts.windows(2) {
        run += ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
        if run >= reach {
            return norm([w[1][0] - pts[0][0], w[1][1] - pts[0][1]]);
        }
    }
    let last = pts[pts.len() - 1];
    norm([last[0] - pts[0][0], last[1] - pts[0][1]])
}

fn degree(edges: &[Edge], n: usize) -> usize {
    edges.iter().filter(|e| e.alive).map(|e| (e.a == n) as usize + (e.b == n) as usize).sum()
}

fn smooth(pts: &[[f32; 2]], radius: usize, passes: usize) -> Vec<[f32; 2]> {
    let mut cur = pts.to_vec();
    for _ in 0..passes {
        let mut next = cur.clone();
        for i in 1..cur.len().saturating_sub(1) {
            let r = radius.min(i).min(cur.len() - 1 - i);
            let (mut sx, mut sy) = (0., 0.);
            for p in &cur[i - r..=i + r] {
                sx += p[0];
                sy += p[1];
            }
            let n = (2 * r + 1) as f32;
            next[i] = [sx / n, sy / n];
        }
        cur = next;
    }
    cur
}

fn simplify(pts: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (pa, pb) = (pts[a], pts[b]);
        let (dx, dy) = (pb[0] - pa[0], pb[1] - pa[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let mut best = (0., a);
        for i in a + 1..b {
            let p = pts[i];
            let d = if len < 1e-6 {
                ((p[0] - pa[0]).powi(2) + (p[1] - pa[1]).powi(2)).sqrt()
            } else {
                ((p[0] - pa[0]) * dy - (p[1] - pa[1]) * dx).abs() / len
            };
            if d > best.0 {
                best = (d, i);
            }
        }
        if best.0 > eps {
            keep[best.1] = true;
            stack.push((a, best.1));
            stack.push((best.1, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("input png");
    let output = args.next().expect("output json");
    let preview = args.next();
    let img = image::open(&input).expect("open lettering").to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);

    // A slightly softened alpha re-thresholded at half gives a smooth outline without the fringe.
    let alpha: Vec<f32> = img.pixels().map(|p| p[3] as f32 / 255.).collect();
    let soft = box_blur(&alpha, w, h, 2);
    let mut mask = Grid { w, h, v: soft.iter().map(|&a| a >= 0.5).collect() };
    let mut parts = components(&mask, true, true);
    parts.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let areas: Vec<usize> = parts.iter().map(Vec::len).collect();
    eprintln!("ink components by area: {areas:?}");
    for part in parts.iter().filter(|c| c.len() < 120) {
        for &i in part {
            mask.v[i] = false;
        }
    }
    for hole in components(&mask, false, false) {
        let border = hole.iter().any(|&i| {
            let (x, y) = mask.xy(i);
            x == 0 || y == 0 || x as usize == w - 1 || y as usize == h - 1
        });
        if !border && hole.len() < 80 {
            for i in hole {
                mask.v[i] = true;
            }
        }
    }

    let dist = distance(&mask);
    let mut skel = Grid { w, h, v: mask.v.clone() };
    zhang_suen(&mut skel);
    let mut radii: Vec<f32> = (0..skel.v.len()).filter(|&i| skel.v[i]).map(|i| dist[i]).collect();
    radii.sort_by(f32::total_cmp);
    let r = radii[radii.len() / 2];
    eprintln!("skeleton pixels {}, nib radius {r:.2}", radii.len());

    // Nodes: endpoints and junction clusters.
    let is_node = |i: usize| skel.v[i] && skel.degree(i) != 2;
    let mut node_of = vec![usize::MAX; skel.v.len()];
    let mut nodes: Vec<[f32; 2]> = Vec::new();
    for i in 0..skel.v.len() {
        if !is_node(i) || node_of[i] != usize::MAX {
            continue;
        }
        let id = nodes.len();
        let mut stack = vec![i];
        node_of[i] = id;
        let (mut sx, mut sy, mut n) = (0., 0., 0.);
        while let Some(j) = stack.pop() {
            let (x, y) = skel.xy(j);
            sx += x as f32;
            sy += y as f32;
            n += 1.;
            if skel.degree(j) >= 3 {
                for k in skel.neighbours(j) {
                    if node_of[k] == usize::MAX && skel.degree(k) >= 3 {
                        node_of[k] = id;
                        stack.push(k);
                    }
                }
            }
        }
        nodes.push([sx / n + 0.5, sy / n + 0.5]);
    }
    let centre = |i: usize| {
        let (x, y) = skel.xy(i);
        [x as f32 + 0.5, y as f32 + 0.5]
    };

    let mut edges: Vec<Edge> = Vec::new();
    let mut visited = vec![false; skel.v.len()];
    let mut direct = std::collections::HashSet::new();
    for p in 0..skel.v.len() {
        if !is_node(p) {
            continue;
        }
        for q in skel.neighbours(p).collect::<Vec<_>>() {
            if is_node(q) {
                if node_of[q] != node_of[p] && direct.insert((p.min(q), p.max(q))) {
                    edges.push(Edge { a: node_of[p], b: node_of[q], pts: vec![nodes[node_of[p]], nodes[node_of[q]]], alive: true });
                }
                continue;
            }
            if visited[q] {
                continue;
            }
            visited[q] = true;
            let mut pts = vec![nodes[node_of[p]], centre(q)];
            let (mut prev, mut cur) = (p, q);
            let end = loop {
                let next: Vec<usize> = skel.neighbours(cur).filter(|&k| k != prev).collect();
                if let Some(&k) = next.iter().find(|&&k| is_node(k)) {
                    pts.push(nodes[node_of[k]]);
                    break node_of[k];
                }
                match next.into_iter().find(|&k| !visited[k]) {
                    Some(k) => {
                        visited[k] = true;
                        pts.push(centre(k));
                        prev = cur;
                        cur = k;
                    }
                    None => break node_of[p],
                }
            };
            edges.push(Edge { a: node_of[p], b: end, pts, alive: true });
        }
    }
    // Closed loops with no node of their own.
    for i in 0..skel.v.len() {
        if !skel.v[i] || visited[i] || is_node(i) {
            continue;
        }
        let id = nodes.len();
        nodes.push(centre(i));
        visited[i] = true;
        let mut pts = vec![centre(i)];
        let (mut prev, mut cur) = (usize::MAX, i);
        while let Some(k) = skel.neighbours(cur).find(|&k| k != prev && !visited[k]) {
            visited[k] = true;
            pts.push(centre(k));
            prev = cur;
            cur = k;
        }
        pts.push(centre(i));
        edges.push(Edge { a: id, b: id, pts, alive: true });
    }
    eprintln!("graph: {} nodes, {} edges", nodes.len(), edges.len());

    // Prune the hairs a jagged outline grows, fuse crossings that thinning split into two
    // junctions, and join runs that pass straight through a node.
    loop {
        let mut changed = false;
        for e in 0..edges.len() {
            if !edges[e].alive || edges[e].a == edges[e].b {
                continue;
            }
            let (da, db) = (degree(&edges, edges[e].a), degree(&edges, edges[e].b));
            if ((da == 1 && db >= 3) || (db == 1 && da >= 3)) && length(&edges[e].pts) < 1.7 * r {
                edges[e].alive = false;
                changed = true;
            }
        }
        if changed {
            continue;
        }
        for e in 0..edges.len() {
            let Edge { a, b, alive, .. } = edges[e];
            if !alive || a == b || degree(&edges, a) < 3 || degree(&edges, b) < 3 || length(&edges[e].pts) >= 1.1 * r {
                continue;
            }
            let mid = [(nodes[a][0] + nodes[b][0]) / 2., (nodes[a][1] + nodes[b][1]) / 2.];
            nodes[a] = mid;
            edges[e].alive = false;
            for f in edges.iter_mut().filter(|f| f.alive) {
                if f.a == b {
                    f.a = a;
                }
                if f.b == b {
                    f.b = a;
                }
                if f.a == a {
                    f.pts[0] = mid;
                }
                if f.b == a {
                    *f.pts.last_mut().unwrap() = mid;
                }
            }
            changed = true;
            break;
        }
        if changed {
            continue;
        }
        for n in 0..nodes.len() {
            let ids: Vec<usize> = (0..edges.len()).filter(|&e| edges[e].alive && (edges[e].a == n || edges[e].b == n)).collect();
            if ids.len() != 2 || degree(&edges, n) != 2 {
                continue;
            }
            let (mut e1, mut e2) = (edges[ids[0]].clone(), edges[ids[1]].clone());
            if e1.b != n {
                e1.pts.reverse();
                std::mem::swap(&mut e1.a, &mut e1.b);
            }
            if e2.a != n {
                e2.pts.reverse();
                std::mem::swap(&mut e2.a, &mut e2.b);
            }
            e1.pts.extend_from_slice(&e2.pts[1..]);
            edges[ids[0]] = Edge { a: e1.a, b: e2.b, pts: e1.pts, alive: true };
            edges[ids[1]].alive = false;
            changed = true;
            break;
        }
        if !changed {
            break;
        }
    }
    let alive: Vec<usize> = (0..edges.len()).filter(|&e| edges[e].alive).collect();
    eprintln!("after pruning: {} edges", alive.len());

    // Components of the edge graph, written left to right.
    let mut comp = vec![usize::MAX; nodes.len()];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &e in &alive {
        let start = edges[e].a;
        if comp[start] != usize::MAX {
            continue;
        }
        let id = groups.len();
        let mut stack = vec![start];
        comp[start] = id;
        let mut members = Vec::new();
        while let Some(n) = stack.pop() {
            members.push(n);
            for &f in &alive {
                let other = if edges[f].a == n { edges[f].b } else if edges[f].b == n { edges[f].a } else { continue };
                if comp[other] == usize::MAX {
                    comp[other] = id;
                    stack.push(other);
                }
            }
        }
        groups.push(members);
    }
    let group_edges = |g: usize| -> Vec<usize> { alive.iter().copied().filter(|&e| comp[edges[e].a] == g).collect() };
    let min_x = |g: usize| group_edges(g).iter().flat_map(|&e| edges[e].pts.iter().map(|p| p[0])).fold(f32::MAX, f32::min);
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by(|&a, &b| min_x(a).total_cmp(&min_x(b)));

    // Isolated dots never grow a skeleton edge.
    let mut dots: Vec<[f32; 3]> = Vec::new();
    for i in 0..skel.v.len() {
        if skel.v[i] && skel.degree(i) == 0 {
            let c = centre(i);
            dots.push([c[0], c[1], dist[i]]);
        }
    }

    // The pen walks each piece from its leftmost end, carrying on as straight as it can at
    // every junction. A short dead end it ran into is retraced, as a hand does up an i; a
    // branch it passed is grown from that junction at the moment the pen went by, so nothing
    // is left to pop in after the word.
    let reach = 2. * r;
    let lift = 6. * r;
    let mut clock = 0f32;
    // (start time, points, nib)
    let mut timed: Vec<(f32, Vec<[f32; 2]>, f32)> = Vec::new();
    let mut leftover_dots: Vec<[f32; 3]> = dots.clone();
    let mut pieces = Vec::new();
    for g in order {
        let mine = group_edges(g);
        let total: f32 = mine.iter().map(|&e| length(&edges[e].pts)).sum();
        if total < 1.5 * r {
            let pts: Vec<[f32; 2]> = mine.iter().flat_map(|&e| edges[e].pts.clone()).collect();
            let c = pts.iter().fold([0., 0.], |s, p| [s[0] + p[0], s[1] + p[1]]);
            let n = pts.len() as f32;
            let (cx, cy) = (c[0] / n, c[1] / n);
            let inside = dist[(cy as usize).min(h - 1) * w + (cx as usize).min(w - 1)];
            leftover_dots.push([cx, cy, inside.max(r)]);
        } else {
            pieces.push(g);
        }
    }
    for g in pieces {
        let mine = group_edges(g);
        if !timed.is_empty() {
            clock += lift;
        }
        let mut used: std::collections::HashSet<usize> = Default::default();
        let ends: Vec<usize> = groups[g].iter().copied().filter(|&n| degree(&edges, n) == 1).collect();
        let pool = if ends.is_empty() { groups[g].clone() } else { ends };
        let start = *pool.iter().min_by(|&&a, &&b| nodes[a][0].total_cmp(&nodes[b][0])).unwrap();
        let mut last_dir: Vec<Option<[f32; 2]>> = vec![None; nodes.len()];
        let mut left_at: Vec<f32> = vec![0.; nodes.len()];
        let mut visits = vec![start];
        let (mut at, mut dir, mut prev) = (start, None::<[f32; 2]>, usize::MAX);
        let mut line = vec![nodes[start]];
        let mut line_start = clock;
        let mut end = clock;
        loop {
            let mut options: Vec<(f32, usize, bool)> = Vec::new();
            for &e in mine.iter().filter(|e| !used.contains(e)) {
                for forward in [true, false] {
                    if (forward && edges[e].a != at) || (!forward && edges[e].b != at) {
                        continue;
                    }
                    let mut pts = edges[e].pts.clone();
                    if !forward {
                        pts.reverse();
                    }
                    let out = heading(&pts, reach);
                    let score = match dir {
                        Some(d) => d[0] * out[0] + d[1] * out[1],
                        None => out[0] * 0.6 + out[1] * 0.4,
                    };
                    options.push((score, e, forward));
                }
            }
            if let Some(&(_, e, forward)) = options.iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
                let mut pts = edges[e].pts.clone();
                if !forward {
                    pts.reverse();
                }
                used.insert(e);
                line.extend_from_slice(&pts[1..]);
                let mut back = pts.clone();
                back.reverse();
                let incoming = heading(&back, reach);
                dir = Some([-incoming[0], -incoming[1]]);
                left_at[at] = clock;
                clock += length(&pts);
                end = end.max(clock);
                prev = at;
                at = if forward { edges[e].b } else { edges[e].a };
                last_dir[at] = dir;
                visits.push(at);
                continue;
            }
            if line.len() > 1 {
                timed.push((line_start, std::mem::take(&mut line), r));
            }
            let resume = visits.iter().rev().copied().find(|&n| mine.iter().any(|&e| !used.contains(&e) && (edges[e].a == n || edges[e].b == n)));
            let Some(n) = resume else { break };
            let since = clock - left_at[n];
            clock = if n == prev && degree(&edges, at) == 1 && since < 10. * r { clock + since } else { left_at[n] };
            end = end.max(clock);
            line_start = clock;
            at = n;
            prev = usize::MAX;
            dir = last_dir[n];
            line = vec![nodes[n]];
        }
        clock = end;
        // Dots over this piece go in once it is written.
        let (lo, hi) = mine.iter().flat_map(|&e| edges[e].pts.iter().map(|p| p[0])).fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        let mut mine_dots: Vec<[f32; 3]> = Vec::new();
        leftover_dots.retain(|d| {
            let here = d[0] >= lo - r && d[0] <= hi + r;
            if here {
                mine_dots.push(*d);
            }
            !here
        });
        mine_dots.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for d in mine_dots {
            clock += 2. * r;
            timed.push((clock, vec![[d[0], d[1]]], d[2].max(r)));
            clock += 3. * r;
        }
    }
    for d in leftover_dots {
        clock += 2. * r;
        timed.push((clock, vec![[d[0], d[1]]], d[2].max(r)));
        clock += 3. * r;
    }
    let duration = clock;

    // Smooth the pixel steps away, then keep only the points the curve needs.
    let ordered: Vec<(f32, Vec<[f32; 2]>, f32)> =
        timed.into_iter().map(|(t, s, rad)| (t, if s.len() > 1 { simplify(&smooth(&s, 3, 3), 0.2) } else { s }, rad)).collect();

    // Box around the ink and colour stops read from the source pixels.
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (_, s, rad) in &ordered {
        for p in s {
            x0 = x0.min(p[0] - rad);
            y0 = y0.min(p[1] - rad);
            x1 = x1.max(p[0] + rad);
            y1 = y1.max(p[1] + rad);
        }
    }
    let bands = 12;
    let mut stops = Vec::new();
    for b in 0..bands {
        let (a, z) = (x0 + (x1 - x0) * b as f32 / bands as f32, x0 + (x1 - x0) * (b + 1) as f32 / bands as f32);
        let (mut sum, mut n) = ([0f32; 3], 0f32);
        for y in y0.max(0.) as u32..(y1 as u32).min(h as u32) {
            for x in a.max(0.) as u32..(z as u32).min(w as u32) {
                let p = img.get_pixel(x, y);
                if p[3] > 220 {
                    for c in 0..3 {
                        sum[c] += p[c] as f32 / 255.;
                    }
                    n += 1.;
                }
            }
        }
        if n > 0. {
            stops.push([(b as f32 + 0.5) / bands as f32, sum[0] / n, sum[1] / n, sum[2] / n]);
        }
    }

    let total: f32 = ordered.iter().map(|(_, s, _)| length(s)).sum();
    let points: usize = ordered.iter().map(|(_, s, _)| s.len()).sum();
    eprintln!("{} strokes, {} points, ink length {total:.0}px, timeline {duration:.0}px, box {x0:.0},{y0:.0} - {x1:.0},{y1:.0}", ordered.len(), points);

    let mut json = String::new();
    let _ = write!(json, "{{\n  \"size\": [{:.1}, {:.1}],\n  \"nib\": {:.2},\n  \"duration\": {:.1},\n  \"stops\": [", x1 - x0, y1 - y0, r, duration);
    for (k, s) in stops.iter().enumerate() {
        let _ = write!(json, "{}[{:.3}, {:.3}, {:.3}, {:.3}]", if k > 0 { ", " } else { "" }, s[0], s[1], s[2], s[3]);
    }
    json.push_str("],\n  \"strokes\": [\n");
    for (k, (t, s, rad)) in ordered.iter().enumerate() {
        let _ = write!(json, "    {{\"at\": {:.1}, \"nib\": {:.2}, \"points\": [", t, rad);
        for (j, p) in s.iter().enumerate() {
            let _ = write!(json, "{}{:.1},{:.1}", if j > 0 { "," } else { "" }, p[0] - x0, p[1] - y0);
        }
        let _ = write!(json, "]}}{}\n", if k + 1 < ordered.len() { "," } else { "" });
    }
    json.push_str("  ]\n}\n");
    std::fs::write(&output, json).expect("write json");

    if let Some(dir) = preview {
        std::fs::create_dir_all(&dir).unwrap();
        // Order sheet: source ink in grey, each stroke in its own hue.
        let mut sheet = RgbaImage::from_pixel(w as u32, h as u32, Rgba([255, 255, 255, 255]));
        for i in 0..mask.v.len() {
            if mask.v[i] {
                let (x, y) = mask.xy(i);
                sheet.put_pixel(x as u32, y as u32, Rgba([225, 225, 225, 255]));
            }
        }
        let n = ordered.len().max(1);
        for (k, (_, s, rad)) in ordered.iter().enumerate() {
            let hue = k as f32 / n as f32;
            let c = hsv(hue, 0.75, 0.85);
            stroke_into(&mut sheet, s, rad * 0.45, c, f32::MAX);
            if let Some(p) = s.first() {
                stroke_into(&mut sheet, &[*p], rad * 0.8, [0, 0, 0], f32::MAX);
            }
        }
        sheet.save(format!("{dir}/order.png")).unwrap();
        // Progress strip: the redrawn ink at a few moments of the writing.
        let frames = [0.12f32, 0.24, 0.36, 0.48, 0.6, 0.72, 0.84, 1.0];
        let fh = (y1 - y0 + 20.) as u32;
        let mut strip = RgbaImage::from_pixel(w as u32, fh * frames.len() as u32, Rgba([16, 16, 22, 255]));
        for (f, t) in frames.iter().enumerate() {
            let now = duration * t;
            for (at, s, rad) in &ordered {
                if now <= *at {
                    continue;
                }
                let shifted: Vec<[f32; 2]> = s.iter().map(|p| [p[0], p[1] - y0 + 10. + (f as u32 * fh) as f32]).collect();
                stroke_into(&mut strip, &shifted, *rad, [235, 235, 245], now - at);
            }
        }
        strip.save(format!("{dir}/progress.png")).unwrap();
    }
}

fn hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let i = (h * 6.).floor();
    let f = h * 6. - i;
    let (p, q, t) = (v * (1. - s), v * (1. - f * s), v * (1. - (1. - f) * s));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [(r * 255.) as u8, (g * 255.) as u8, (b * 255.) as u8]
}

/// Paints a round-nib stroke up to `budget` pixels of its length.
fn stroke_into(img: &mut RgbaImage, pts: &[[f32; 2]], r: f32, c: [u8; 3], budget: f32) {
    let mut segs: Vec<([f32; 2], [f32; 2])> = Vec::new();
    if pts.len() == 1 {
        segs.push((pts[0], pts[0]));
    }
    let mut left = budget;
    for w in pts.windows(2) {
        if left <= 0. {
            break;
        }
        let len = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
        let t = if len > left { left / len } else { 1. };
        segs.push((w[0], [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]));
        left -= len;
    }
    for (a, b) in segs {
        let (minx, maxx) = (a[0].min(b[0]) - r - 1., a[0].max(b[0]) + r + 1.);
        let (miny, maxy) = (a[1].min(b[1]) - r - 1., a[1].max(b[1]) + r + 1.);
        for y in miny.max(0.) as u32..(maxy.max(0.) as u32).min(img.height()) {
            for x in minx.max(0.) as u32..(maxx.max(0.) as u32).min(img.width()) {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 0. { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0., 1.) } else { 0. };
                let d = ((p[0] - a[0] - dx * t).powi(2) + (p[1] - a[1] - dy * t).powi(2)).sqrt();
                let cov = (r + 0.5 - d).clamp(0., 1.);
                if cov > 0. {
                    let o = img.get_pixel_mut(x, y);
                    for k in 0..3 {
                        o[k] = (o[k] as f32 + (c[k] as f32 - o[k] as f32) * cov) as u8;
                    }
                }
            }
        }
    }
}
