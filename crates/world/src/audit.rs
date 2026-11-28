//! The map audit: reads a place's road graph for the things a real street map never has,
//! and says where each one is.
//!
//! - **Unreachable**: a road you cannot drive to from the main network.
//! - **Loop**: a road that leaves a junction and comes back to it having met nothing (a
//!   teardrop), or one whose two ends are the same node.
//! - **Dead end**: a road that ends at nothing, in a bulb or without one. The caller says
//!   where one may be (a cul-de-sac in a suburb, a pier road, an authored lookout); a road
//!   that runs off the edge of the place is not one.
//! - **Stub**: a dead end shorter than [`STUB_M`], wherever it is: too short to be a street.
//! - **Unjoined**: a dead end whose tip lies on another road at the same height without
//!   sharing a node with it: it looks like a junction and nothing can turn there.
//!
//! `crates/app/tests/maps.rs` runs it over every built-in world.

use alloc::vec;
use alloc::vec::Vec;

use place::{Place, RoadClass};

use crate::math::{segment_distance, V2};

/// A dead end shorter than this (from its last junction, bulb included) is a stub.
pub const STUB_M: f32 = 40.0;
/// A road ending within this of the place's edge runs off the map: not a dead end.
pub const EDGE_M: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Unreachable,
    Loop,
    DeadEnd,
    Stub,
    Unjoined,
}

/// A tip this near another road's height is at grade with it.
const GRADE_M: f32 = 2.0;

/// One thing wrong with the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finding {
    pub fault: Fault,
    /// Where: the dead end's tip, the loop's junction, a node of the unreachable roads.
    pub at: [f32; 2],
    pub class: RoadClass,
    /// Length of the road in question, m.
    pub len_m: f32,
}

fn length(profile: &[[f32; 3]]) -> f32 {
    profile
        .windows(2)
        .map(|w| (V2::new(w[1][0], w[1][2]) - V2::new(w[0][0], w[0][2])).length())
        .sum()
}

/// Everything wrong with `place`'s roads, in node order. `dead_end_ok(p)` says whether a
/// road may end at `p` (and a loop hang there).
pub fn roads(place: &Place, dead_end_ok: impl Fn([f32; 2]) -> bool) -> Vec<Finding> {
    let g = &place.roads;
    let n = g.nodes.len();
    let lens: Vec<f32> = g.edges.iter().map(|e| length(&e.profile)).collect();
    // Edges at each node (a self-loop once).
    let mut at: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (k, e) in g.edges.iter().enumerate() {
        at[e.a as usize].push(k as u32);
        if e.b != e.a {
            at[e.b as usize].push(k as u32);
        }
    }
    let other = |k: u32, node: u32| {
        let e = &g.edges[k as usize];
        if e.a == node {
            e.b
        } else {
            e.a
        }
    };
    let mut out = Vec::new();

    // Unreachable: every component but the longest.
    let mut comp = vec![u32::MAX; n];
    let mut comp_len: Vec<f32> = Vec::new();
    for start in 0..n {
        if comp[start] != u32::MAX || at[start].is_empty() {
            continue;
        }
        let c = comp_len.len() as u32;
        let (mut stack, mut total) = (vec![start as u32], 0.0);
        comp[start] = c;
        while let Some(u) = stack.pop() {
            for &k in &at[u as usize] {
                // Each edge counted from its `a` end.
                if g.edges[k as usize].a == u {
                    total += lens[k as usize];
                }
                let v = other(k, u);
                if comp[v as usize] == u32::MAX {
                    comp[v as usize] = c;
                    stack.push(v);
                }
            }
        }
        comp_len.push(total);
    }
    let main = (0..comp_len.len())
        .max_by(|&a, &b| comp_len[a].total_cmp(&comp_len[b]))
        .unwrap_or(0) as u32;
    let mut seen = vec![false; comp_len.len()];
    for u in 0..n {
        let c = comp[u];
        if c == u32::MAX || c == main || seen[c as usize] {
            continue;
        }
        seen[c as usize] = true;
        out.push(Finding {
            fault: Fault::Unreachable,
            at: g.nodes[u].pos,
            class: g.edges[at[u][0] as usize].class,
            len_m: comp_len[c as usize],
        });
    }

    let o = place.header.origin_m();
    let size = [
        f32::from(place.header.size_chunks[0]) * place.header.chunk_size_m,
        f32::from(place.header.size_chunks[1]) * place.header.chunk_size_m,
    ];
    let off_the_map = |p: [f32; 2]| {
        p[0] < o[0] + EDGE_M
            || p[1] < o[1] + EDGE_M
            || p[0] > o[0] + size[0] - EDGE_M
            || p[1] > o[1] + size[1] - EDGE_M
    };
    // A bulb: two edges between the same two nodes, the far one having nothing else. Its
    // far node is the tip of a dead end; the bulb's own length is half its two edges.
    let bulb_tip = |u: usize| -> bool {
        at[u].len() == 2 && at[u][0] != at[u][1] && {
            let (j, k) = (at[u][0], at[u][1]);
            let v = other(j, u as u32);
            v != u as u32 && other(k, u as u32) == v
        }
    };
    for u in 0..n {
        // Self-loops.
        for &k in &at[u] {
            let e = &g.edges[k as usize];
            if e.a == e.b && !dead_end_ok(g.nodes[u].pos) {
                out.push(Finding {
                    fault: Fault::Loop,
                    at: g.nodes[u].pos,
                    class: e.class,
                    len_m: lens[k as usize],
                });
            }
        }
        let tip = bulb_tip(u);
        if at[u].len() == 1 || tip {
            // A dead end: walk back to the last junction.
            let first = at[u][0];
            if g.edges[first as usize].a == g.edges[first as usize].b {
                continue;
            }
            let (mut node, mut via, mut len) =
                (other(first, u as u32), first, lens[first as usize]);
            // The dead end's own road, back to its junction: a chunk border may cut it
            // within a road's width of the tip, and a road does not fail to join itself.
            let mut own = vec![first];
            if tip {
                len = 0.5 * (lens[at[u][0] as usize] + lens[at[u][1] as usize]);
                // Off the bulb's near node by its one other edge.
                let near = node as usize;
                let Some(&next) = at[near].iter().find(|&&k| k != at[u][0] && k != at[u][1]) else {
                    continue;
                };
                if at[near].len() != 3 {
                    // A bulb on a junction: the junction is where it hangs.
                    node = near as u32;
                    via = u32::MAX;
                } else {
                    len += lens[next as usize];
                    node = other(next, near as u32);
                    via = next;
                    own.push(next);
                }
            }
            let mut steps = 0;
            while via != u32::MAX && at[node as usize].len() == 2 && steps < g.edges.len() {
                let next = if at[node as usize][0] == via {
                    at[node as usize][1]
                } else {
                    at[node as usize][0]
                };
                len += lens[next as usize];
                node = other(next, node);
                via = next;
                steps += 1;
                own.push(next);
            }
            let p = g.nodes[u].pos;
            if off_the_map(p) {
                continue;
            }
            // On another road's asphalt, at its height, with no node there.
            let (tip, y) = (V2::new(p[0], p[1]), g.nodes[u].elevation);
            let touches = g.edges.iter().enumerate().any(|(k, e)| {
                e.a != u as u32
                    && e.b != u as u32
                    && !own.contains(&(k as u32))
                    && e.profile.windows(2).any(|w| {
                        let (a, b) = (V2::new(w[0][0], w[0][2]), V2::new(w[1][0], w[1][2]));
                        segment_distance(tip, a, b).0 < 0.5 * e.width_m
                            && (0.5 * (w[0][1] + w[1][1]) - y).abs() < GRADE_M
                    })
            });
            let fault = if touches {
                Fault::Unjoined
            } else if len < STUB_M {
                Fault::Stub
            } else if dead_end_ok(p) {
                continue;
            } else {
                Fault::DeadEnd
            };
            out.push(Finding {
                fault,
                at: p,
                class: g.edges[first as usize].class,
                len_m: len,
            });
        } else if at[u].len() >= 3 {
            // Teardrops: out of this junction by one edge and back by another, through
            // nodes that meet nothing. Found once, from the lower edge.
            for &k in &at[u] {
                if g.edges[k as usize].a == g.edges[k as usize].b {
                    continue;
                }
                let (mut node, mut via, mut len) = (other(k, u as u32), k, lens[k as usize]);
                let mut steps = 0;
                while node != u as u32 && at[node as usize].len() == 2 && steps < g.edges.len() {
                    let next = if at[node as usize][0] == via {
                        at[node as usize][1]
                    } else {
                        at[node as usize][0]
                    };
                    len += lens[next as usize];
                    node = other(next, node);
                    via = next;
                    steps += 1;
                }
                // A bulb on the junction itself is the dead end above, not a teardrop.
                let bulb = steps == 1 && len < 4.0 * core::f32::consts::PI * 14.0;
                if node == u as u32 && k < via && !bulb && !dead_end_ok(g.nodes[u].pos) {
                    out.push(Finding {
                        fault: Fault::Loop,
                        at: g.nodes[u].pos,
                        class: g.edges[k as usize].class,
                        len_m: len,
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use place::{Edge, Node};

    fn place(nodes: &[[f32; 2]], edges: &[(u32, u32)]) -> Place {
        let mut p = Place::test_grid();
        p.header.chunk_origin = [0, 0];
        p.header.size_chunks = [8, 8];
        p.roads.nodes = nodes
            .iter()
            .map(|&pos| Node {
                pos,
                elevation: 0.0,
            })
            .collect();
        let proto = p.roads.edges[0].clone();
        p.roads.edges = edges
            .iter()
            .map(|&(a, b)| {
                let (pa, pb) = (nodes[a as usize], nodes[b as usize]);
                Edge {
                    a,
                    b,
                    class: RoadClass::Local,
                    // A loop's profile goes out and back so it has a length.
                    profile: if a == b {
                        vec![
                            [pa[0], 0.0, pa[1]],
                            [pa[0] + 20.0, 0.0, pa[1]],
                            [pa[0], 0.0, pa[1]],
                        ]
                    } else {
                        vec![[pa[0], 0.0, pa[1]], [pb[0], 0.0, pb[1]]]
                    },
                    ..proto.clone()
                }
            })
            .collect();
        p
    }

    /// Two 200 m blocks side by side: six nodes, the middle street between them.
    const BLOCK: [[f32; 2]; 6] = [
        [200.0, 200.0],
        [400.0, 200.0],
        [600.0, 200.0],
        [600.0, 400.0],
        [400.0, 400.0],
        [200.0, 400.0],
    ];
    const RING: [(u32, u32); 7] = [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (5, 0), (1, 4)];

    fn faults(nodes: &[[f32; 2]], edges: &[(u32, u32)], ok: bool) -> Vec<(Fault, [f32; 2])> {
        roads(&place(nodes, edges), |_| ok)
            .iter()
            .map(|f| (f.fault, f.at))
            .collect()
    }

    #[test]
    fn two_blocks_are_clean() {
        assert_eq!(faults(&BLOCK, &RING, false), []);
    }

    #[test]
    fn a_dead_end_is_found_unless_allowed_and_a_stub_always() {
        let mut nodes = BLOCK.to_vec();
        nodes.push([700.0, 200.0]);
        let mut edges = RING.to_vec();
        edges.push((2, 6));
        assert_eq!(
            faults(&nodes, &edges, false),
            [(Fault::DeadEnd, [700.0, 200.0])]
        );
        assert_eq!(faults(&nodes, &edges, true), []);
        nodes[6] = [620.0, 200.0];
        assert_eq!(
            faults(&nodes, &edges, true),
            [(Fault::Stub, [620.0, 200.0])]
        );
    }

    #[test]
    fn a_dead_end_on_another_road_is_unjoined() {
        // A street from the corner to the middle of the far side, with no node there.
        let mut nodes = BLOCK.to_vec();
        nodes.push([500.0, 400.0]);
        let mut edges = RING.to_vec();
        edges.push((2, 6));
        assert_eq!(
            faults(&nodes, &edges, true),
            [(Fault::Unjoined, [500.0, 400.0])]
        );
    }

    #[test]
    fn a_dead_end_cut_near_its_tip_is_not_unjoined_to_itself() {
        // A lookout road cut by a node 3 m short of its end.
        let mut nodes = BLOCK.to_vec();
        nodes.extend([[697.0, 200.0], [700.0, 200.0]]);
        let mut edges = RING.to_vec();
        edges.extend([(2, 6), (6, 7)]);
        assert_eq!(faults(&nodes, &edges, true), []);
    }

    #[test]
    fn a_road_off_the_edge_of_the_place_is_not_a_dead_end() {
        let mut nodes = BLOCK.to_vec();
        nodes.push([1010.0, 200.0]);
        let mut edges = RING.to_vec();
        edges.push((2, 6));
        assert_eq!(faults(&nodes, &edges, false), []);
    }

    #[test]
    fn a_bulb_is_a_dead_end_at_its_tip() {
        // A street off the blocks ending in a bulb: two edges from its end to the tip.
        let mut nodes = BLOCK.to_vec();
        nodes.extend([[700.0, 200.0], [724.0, 200.0]]);
        let mut edges = RING.to_vec();
        edges.extend([(2, 6), (6, 7), (6, 7)]);
        assert_eq!(
            faults(&nodes, &edges, false),
            [(Fault::DeadEnd, [724.0, 200.0])]
        );
        assert_eq!(faults(&nodes, &edges, true), []);
    }

    #[test]
    fn a_teardrop_and_a_self_loop_are_loops() {
        // Out of a corner, round two nodes and back to it.
        let mut nodes = BLOCK.to_vec();
        nodes.extend([[700.0, 150.0], [700.0, 250.0]]);
        let mut edges = RING.to_vec();
        edges.extend([(2, 6), (6, 7), (7, 2)]);
        assert_eq!(
            faults(&nodes, &edges, false),
            [(Fault::Loop, [600.0, 200.0])]
        );
        let mut edges = RING.to_vec();
        edges.push((3, 3));
        assert_eq!(
            faults(&BLOCK, &edges, false),
            [(Fault::Loop, [600.0, 400.0])]
        );
    }

    #[test]
    fn roads_off_the_network_are_unreachable() {
        let mut nodes = BLOCK.to_vec();
        nodes.extend([[700.0, 600.0], [800.0, 600.0], [800.0, 700.0]]);
        let mut edges = RING.to_vec();
        edges.extend([(6, 7), (7, 8), (8, 6)]);
        assert_eq!(
            faults(&nodes, &edges, true),
            [(Fault::Unreachable, [700.0, 600.0])]
        );
    }
}

/// Ground showing through pavement this much above it counts (the ground is graded
/// [`crate::mesh::terrain::UNDER_ROAD_M`] under it).
pub const POKE_M: f32 = 0.005;

/// Spacing of [`ground_through_pavement`]'s samples.
pub const POKE_STEP_M: f32 = 0.5;

/// A point where the ground shows through the pavement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Poke {
    pub at: [f32; 2],
    /// How far the ground stands above the pavement, m.
    pub by: f32,
    /// On a junction's fan (else on a road's ribbon).
    pub junction: bool,
    /// The road's class (on a fan, its widest arm's).
    pub class: RoadClass,
}

/// Where the ground pokes up through the asphalt: points on junction fans and road
/// ribbons (every [`POKE_STEP_M`]) where the terrain mesh lies above the pavement drawn
/// there. A road more than a deck's clearance under the ground is in a tunnel of the
/// other level, not poked through: skipped.
pub fn ground_through_pavement(
    net: &crate::roads::Network,
    grid: &crate::mesh::terrain::TerrainGrid,
) -> Vec<Poke> {
    let mut out = Vec::new();
    let mut check = |q: V2, y: f32, junction: bool, class: RoadClass| {
        let by = grid.height_at(q.x, q.y) - y;
        if by > POKE_M && by < crate::roads::DECK_CLEARANCE_M {
            out.push(Poke {
                at: [q.x, q.y],
                by,
                junction,
                class,
            });
        }
    };
    for j in &net.junctions {
        let ring = net.junction_ring(j);
        if ring.is_empty() {
            continue;
        }
        let class = j
            .ends
            .iter()
            .max_by(|a, b| a.hw.total_cmp(&b.hw))
            .map_or(RoadClass::Local, |e| e.class);
        let c = j.pos.at(j.y);
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            let span = (a - c).xz().length().max((b - c).xz().length());
            let n = (span / POKE_STEP_M) as u32 + 1;
            for u in 0..=n {
                for v in 0..=(n - u) {
                    let (fu, fv) = (u as f32 / n as f32, v as f32 / n as f32);
                    let p = c + (a - c) * fu + (b - c) * fv;
                    check(p.xz(), p.y, true, class);
                }
            }
        }
    }
    for (i, path) in net.paths.iter().enumerate() {
        let (ea, eb) = net.ends(i);
        let (s0, s1) = (ea.trim, path.len() - eb.trim);
        let mut s = s0;
        while s < s1 {
            let mut t = -ea.hw;
            while t <= ea.hw {
                let q = path.xz(s, t);
                check(q, path.y_at(q), false, ea.class);
                t += POKE_STEP_M;
            }
            s += POKE_STEP_M;
        }
    }
    out
}

/// Two roads whose pavements lie on top of each other: a stretch of one road's
/// centerline, past its junctions, running on another road's asphalt at its height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlap {
    /// Where the stretch starts.
    pub at: [f32; 2],
    /// The two edges, the one whose centerline runs on the other's asphalt first.
    pub edges: [u32; 2],
    /// Length of the stretch, m.
    pub len_m: f32,
}

/// A stretch shorter than this is a road's end grazing a neighbor's curb, not an overlap.
pub const OVERLAP_MIN_M: f32 = 6.0;

/// Every stretch, [`OVERLAP_MIN_M`] or longer, where one road's centerline (between its
/// junctions' trims, sampled every meter) runs on another's asphalt (between that one's
/// trims) at its height (within [`crate::roads::DECK_CLEARANCE_M`]: a bridge over a road
/// is not on it). Real roads never share pavement but at a junction or a merge, which the
/// trims leave out.
pub fn overlapping_roads(place: &Place, net: &crate::roads::Network) -> Vec<Overlap> {
    let mut bins = crate::bins::Bins::over(place, 64.0);
    for (i, path) in net.paths.iter().enumerate() {
        let (ea, _) = net.ends(i);
        for w in path.pts.windows(2) {
            bins.insert_seg(w[0], w[1], ea.hw, i as u32);
        }
    }
    let mut out = Vec::new();
    for (i, path) in net.paths.iter().enumerate() {
        let (ea, eb) = net.ends(i);
        let (s0, s1) = (ea.trim, path.len() - eb.trim);
        // The other edge under the current stretch, where it began, how long it is.
        let mut run: Option<(u32, V2, f32)> = None;
        let mut s = s0;
        while s <= s1 {
            let q = path.xz(s, 0.0);
            let y = path.y_at(q);
            let under = bins.holding(q).iter().copied().find(|&k| {
                if k as usize == i {
                    return false;
                }
                let other = &net.paths[k as usize];
                let (ka, kb) = net.ends(k as usize);
                let (t, off) = other.project(q);
                t > ka.trim
                    && t < other.len() - kb.trim
                    && off.abs() < ka.hw
                    && (other.y_at(q) - y).abs() < crate::roads::DECK_CLEARANCE_M
            });
            run = match (run, under) {
                (Some((k, at, len)), Some(u)) if k == u => Some((k, at, len + 1.0)),
                (prev, now) => {
                    if let Some((k, at, len)) = prev {
                        if len >= OVERLAP_MIN_M {
                            out.push(Overlap {
                                at: [at.x, at.y],
                                edges: [i as u32, k],
                                len_m: len,
                            });
                        }
                    }
                    now.map(|u| (u, q, 0.0))
                }
            };
            s += 1.0;
        }
        if let Some((k, at, len)) = run {
            if len >= OVERLAP_MIN_M {
                out.push(Overlap {
                    at: [at.x, at.y],
                    edges: [i as u32, k],
                    len_m: len,
                });
            }
        }
    }
    out
}
