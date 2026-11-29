//! Acceptance tests for `world::collide`: the real specs from `assets/vehicles/` driven
//! through the test town. Scenarios (a wall with open ground in front of it, a clear stretch
//! of curb, a lamp post) are found by searching the collider's own shapes, so they follow the
//! town layout. Run with `--nocapture` to read the measured numbers:
//! `cargo test -p world --test collide -- --nocapture`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use place::Place;
use vehicle::sim::DT;
use vehicle::{step, Assists, FlatGround, VehicleInput, VehicleSpec, VehicleState};
use world::collide::{hit_car, BoxSolid, Impact, OtherCar, Wall};
use world::props::PropKind;
use world::{resolve, WorldCollider};

const GRAMMAR: &str = include_str!("../../../assets/grammar/california_coast_80s.ron");

fn grammar() -> world::Grammar {
    ron::from_str(GRAMMAR).expect("parse grammar")
}

const GANNET: &str = include_str!("../../../assets/vehicles/gannet_gt.ron");
const HOMESTEAD: &str = include_str!("../../../assets/vehicles/homestead_wagon.ron");
const MPH: f32 = 0.447_04;
const STEPS_PER_S: usize = 120;
const SIDEWALK_Y: f32 = world::CURB_M;

/// Counts heap allocations made on the current thread.
struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn allocations() -> usize {
    ALLOCS.with(|n| n.get())
}

fn load(text: &str) -> VehicleSpec {
    let spec: VehicleSpec = ron::from_str(text).expect("spec parses");
    spec.validate().expect("spec validates");
    spec
}

fn cars() -> [VehicleSpec; 2] {
    [load(GANNET), load(HOMESTEAD)]
}

/// The test town with a car parked at a local curb, and its collider.
fn town() -> (Place, WorldCollider) {
    let mut place = Place::test_grid();
    place.props.items.push(place::Prop {
        pos: [-250.0, 0.0, -296.45],
        yaw: std::f32::consts::FRAC_PI_2,
        kind: place::PropKind::ParkedCar {
            vehicle_class: 1,
            hours: place::ALL_HOURS,
        },
    });
    let collider = WorldCollider::build(&place, &grammar());
    (place, collider)
}

fn input(throttle: f32, brake: f32) -> VehicleInput {
    VehicleInput {
        throttle,
        brake,
        steer: 0.0,
        handbrake: false,
    }
}

/// Throttle that holds `mps`.
fn cruise(s: &VehicleState, mps: f32) -> VehicleInput {
    input((0.3 + (mps - s.speed_mps) * 0.5).clamp(0.0, 1.0), 0.0)
}

/// Brakes to a stop, then lets go (held at a standstill the brake selects reverse).
fn stop(s: &VehicleState) -> VehicleInput {
    if s.speed_mps.abs() > 0.3 {
        input(0.0, 1.0)
    } else {
        VehicleInput::default()
    }
}

fn tick(spec: &VehicleSpec, s: &mut VehicleState, inp: VehicleInput, c: &WorldCollider) -> Impact {
    step(spec, s, &inp, &Assists::default(), c);
    resolve(s, spec, c)
}

fn assert_finite(s: &VehicleState) {
    let all = s.pos.iter().chain(&s.rot).chain(&s.vel).chain(&s.ang_vel);
    assert!(all.clone().all(|v| v.is_finite()), "non-finite state {s:?}");
}

fn hspeed(s: &VehicleState) -> f32 {
    (s.vel[0] * s.vel[0] + s.vel[2] * s.vel[2]).sqrt()
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: [f32; 2], b: [f32; 2], s: f32) -> [f32; 2] {
    [a[0] + b[0] * s, a[1] + b[1] * s]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn norm(a: [f32; 2]) -> [f32; 2] {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l]
}

/// Yaw angle with `VehicleState::spawn`'s convention (0 faces `-z`, positive turns left)
/// that faces the ground-plane direction `d`.
fn heading_of(d: [f32; 2]) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    // Exact for the grid's axis-aligned directions, so pinned runs need no platform `atan2`.
    match (d[0], d[1]) {
        (x, z) if x == 0.0 && z < 0.0 => 0.0,
        (x, z) if x == 0.0 && z > 0.0 => PI,
        (x, z) if z == 0.0 && x < 0.0 => FRAC_PI_2,
        (x, z) if z == 0.0 && x > 0.0 => -FRAC_PI_2,
        _ => (-d[0]).atan2(-d[1]),
    }
}

fn xz(p: [f32; 3]) -> [f32; 2] {
    [p[0], p[2]]
}

fn forward2(s: &VehicleState) -> [f32; 2] {
    norm(xz(s.forward()))
}

/// The eight body-box corners, world space (the box `world::collide` collides).
fn body_corners(s: &VehicleState, spec: &VehicleSpec) -> [[f32; 3]; 8] {
    let [len, wid, hgt] = spec.dims_m;
    let low = -spec.cg_height_m + 0.25;
    let (r, u, f) = (s.right(), s.up(), s.forward());
    let mut out = [[0.0; 3]; 8];
    for (k, o) in out.iter_mut().enumerate() {
        let x = if k & 1 == 0 { -0.5 * wid } else { 0.5 * wid };
        let y = if k & 2 == 0 { low } else { low + hgt };
        let z = if k & 4 == 0 { -0.5 * len } else { 0.5 * len };
        for a in 0..3 {
            o[a] = s.pos[a] + r[a] * x + u[a] * y - f[a] * z;
        }
    }
    out
}

/// A car at `ground` facing `heading`, already rolling at `mps` with the gearbox, engine and
/// wheels where a run-up on flat ground left them.
fn launched(spec: &VehicleSpec, ground: [f32; 3], heading: f32, mps: f32) -> VehicleState {
    let flat = FlatGround {
        y: 0.0,
        friction: 1.0,
    };
    let mut run = VehicleState::spawn(spec, [0.0; 3], 0.0);
    while run.speed_mps < mps {
        step(spec, &mut run, &input(1.0, 0.0), &Assists::default(), &flat);
    }
    for _ in 0..STEPS_PER_S / 2 {
        let inp = cruise(&run, mps);
        step(spec, &mut run, &inp, &Assists::default(), &flat);
    }
    let mut s = VehicleState::spawn(spec, ground, heading);
    let f = s.forward();
    s.vel = [f[0] * run.speed_mps, 0.0, f[2] * run.speed_mps];
    s.pos[1] = ground[1] + run.pos[1];
    for (w, r) in s.wheels.iter_mut().zip(&run.wheels) {
        w.spin = r.spin;
        w.compression = r.compression;
    }
    s.engine_rpm = run.engine_rpm;
    s.gear = run.gear;
    s.shift_timer = run.shift_timer;
    s.throttle = run.throttle;
    s.traction_cut = run.traction_cut;
    s.speed_mps = run.speed_mps;
    s
}

fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = sub(b, a);
    let t = (dot(sub(p, a), ab) / dot(ab, ab)).clamp(0.0, 1.0);
    let q = add(a, ab, t);
    dot(sub(p, q), sub(p, q)).sqrt()
}

fn segments_cross(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let side = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let (d1, d2) = (side(a, b, c), side(a, b, d));
    let (d3, d4) = (side(c, d, a), side(c, d, b));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

fn seg_seg_dist(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> f32 {
    if segments_cross(a, b, c, d) {
        return 0.0;
    }
    seg_dist(a, c, d)
        .min(seg_dist(b, c, d))
        .min(seg_dist(c, a, b))
        .min(seg_dist(d, a, b))
}

/// No wall (except `skip`), post or box within `half` of the path `a..b`.
fn clear(c: &WorldCollider, a: [f32; 2], b: [f32; 2], half: f32, skip: Option<usize>) -> bool {
    let walls = c
        .walls
        .iter()
        .enumerate()
        .all(|(i, w)| Some(i) == skip || seg_seg_dist(a, b, w.a, w.b) > half);
    let posts = c.posts.iter().all(|p| seg_dist(p.c, a, b) > half + p.r);
    let boxes = c.boxes.iter().all(|x| {
        let r = (x.half[0] * x.half[0] + x.half[1] * x.half[1]).sqrt();
        seg_dist(x.c, a, b) > half + r
    });
    walls && posts && boxes
}

/// Ground levels along the path `a..b` and two lines `half` to either side, every 0.25 m.
fn levels(c: &WorldCollider, a: [f32; 2], b: [f32; 2], half: f32) -> [Vec<f32>; 3] {
    let d = norm(sub(b, a));
    let side = [-d[1], d[0]];
    let n = (dot(sub(b, a), sub(b, a)).sqrt() / 0.25) as usize + 1;
    [-half, 0.0, half].map(|o| {
        (0..=n)
            .map(|k| {
                let p = add(add(a, sub(b, a), k as f32 / n as f32), side, o);
                c.level_at(p).0
            })
            .collect()
    })
}

/// A wall at least `min_len` long whose outside is level and open for `run` m across a
/// 3.6 m wide lane centered on its midpoint.
fn open_wall(c: &WorldCollider, min_len: f32, run: f32) -> (usize, Wall) {
    for (i, w) in c.walls.iter().enumerate() {
        let len = dot(sub(w.b, w.a), sub(w.b, w.a)).sqrt();
        if len < min_len {
            continue;
        }
        let mid = add(w.a, sub(w.b, w.a), 0.5);
        let (a, b) = (add(mid, w.n, 0.1), add(mid, w.n, run));
        let lv = levels(c, a, b, 1.8);
        let y = lv[1][0];
        if lv.iter().all(|l| l.iter().all(|&v| v == y)) && clear(c, a, b, 1.8, Some(i)) {
            return (i, *w);
        }
    }
    panic!("no open wall in the test town");
}

/// Penetration of the body box behind the plane of `w` (positive when behind it), and the
/// gap between the box and the plane.
fn behind_and_gap(s: &VehicleState, spec: &VehicleSpec, w: &Wall) -> (f32, f32) {
    let mut gap = f32::MAX;
    for p in body_corners(s, spec) {
        gap = gap.min(dot(sub(xz(p), w.a), w.n));
    }
    (-gap, gap)
}

#[test]
fn collider_builds_fast_and_matches_the_meshes() {
    let place = Place::test_grid();
    let t0 = std::time::Instant::now();
    let c = WorldCollider::build(&place, &grammar());
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "collider: {} patches, {} steps, {} walls, {} posts, {} boxes on a {:?} grid in {ms:.1} ms",
        c.patches.len(),
        c.all_steps().len(),
        c.walls.len(),
        c.posts.len(),
        c.boxes.len(),
        c.cells
    );
    // Budget 50 ms (debug, world at opt-level 1); assert 3x so a loaded CI machine does
    // not flake.
    if std::env::var_os("SKYWAVE_ENFORCE_BUDGETS").is_some() {
        assert!(ms < 150.0, "{ms} ms");
    }
    assert_eq!(
        c.posts.len() + c.boxes.len(),
        place.props.items.len(),
        "one solid per prop"
    );
    let walls: usize = place.buildings.iter().map(|b| b.footprint.len()).sum();
    assert_eq!(c.walls.len(), walls);
    assert_eq!(c, WorldCollider::build(&place, &grammar()), "deterministic");
    // Heights where the meshes put them: arterial asphalt, its curb, sidewalk, open ground.
    assert_eq!(c.level_at([150.0, 3.0]).0, 0.0);
    assert_eq!(c.level_at([150.0, 8.0]).0, SIDEWALK_Y);
    assert_eq!(c.level_at([150.0, -8.0]).0, SIDEWALK_Y);
    assert_eq!(c.level_at([1000.0, 1000.0]).0, 0.0);
    // A wheel next to the curb reads the height at which it touches the curb's edge.
    let r = vehicle::sim::WHEEL_RADIUS_M;
    let near = c.ground_at([150.0, 6.9]);
    assert!(near.y > 0.0 && near.y < SIDEWALK_Y, "{near:?}");
    assert!(near.normal[2] < 0.0, "tilted away from the curb: {near:?}");
    assert_eq!(c.ground_at([150.0, 7.0 - r - 0.01]).y, 0.0);
}

#[test]
fn walls_stop_the_car() {
    let (_, c) = town();
    let (_, wall) = open_wall(&c, 6.0, 14.0);
    let mid = add(wall.a, sub(wall.b, wall.a), 0.5);
    for spec in cars() {
        for mph in [20.0, 40.0, 60.0] {
            let v = mph * MPH;
            let start = add(mid, wall.n, 4.0 + 0.5 * spec.dims_m[0]);
            let y = c.level_at(start).0;
            let mut s = launched(
                &spec,
                [start[0], y, start[1]],
                heading_of([-wall.n[0], -wall.n[1]]),
                v,
            );
            let mut hit_at = None;
            let mut worst_behind: f32 = f32::MIN;
            let mut min_gap = f32::MAX;
            let mut rebound: f32 = 0.0;
            let mut min_up: f32 = 1.0;
            for i in 0..4 * STEPS_PER_S {
                let inp = if hit_at.is_none() {
                    cruise(&s, v)
                } else {
                    VehicleInput::default()
                };
                let impact = tick(&spec, &mut s, inp, &c);
                assert_finite(&s);
                if impact.contact && hit_at.is_none() {
                    hit_at = Some(i);
                }
                let (behind, gap) = behind_and_gap(&s, &spec, &wall);
                worst_behind = worst_behind.max(behind);
                min_gap = min_gap.min(gap);
                if hit_at.is_some() {
                    rebound = rebound.max(gap - min_gap);
                }
                min_up = min_up.min(s.up()[1]);
            }
            let (_, gap) = behind_and_gap(&s, &spec, &wall);
            println!(
                "{:15} wall at {mph} mph: rest gap {gap:.3} m, deepest {worst_behind:+.4} m, rebound {rebound:.3} m, min up.y {min_up:.3}, final speed {:.3} m/s",
                spec.id,
                hspeed(&s)
            );
            assert!(hit_at.is_some(), "{} never reached the wall", spec.id);
            assert!(worst_behind < 0.02, "{} passed the wall plane", spec.id);
            assert!(gap < 1.5, "{} stopped {gap} m from the wall", spec.id);
            assert!(rebound <= 0.5, "{} rebounded {rebound} m", spec.id);
            assert!(min_up > 0.8, "{} tipped: up.y {min_up}", spec.id);
            assert!(hspeed(&s) < 0.2, "{} still moving", spec.id);
        }
    }
}

#[test]
fn head_on_at_ten_meters_per_second_bumps_and_rocks() {
    let (_, c) = town();
    let (_, wall) = open_wall(&c, 6.0, 14.0);
    let mid = add(wall.a, sub(wall.b, wall.a), 0.5);
    let v = 10.0;
    for spec in cars() {
        let start = add(mid, wall.n, 3.0 + 0.5 * spec.dims_m[0]);
        let y = c.level_at(start).0;
        let heading = heading_of([-wall.n[0], -wall.n[1]]);
        let mut s = launched(&spec, [start[0], y, start[1]], heading, v);
        let mut hit: Option<(usize, Impact, f32)> = None;
        let mut after = [0.0f32; 2];
        let mut nose_dip: f32 = 0.0;
        let mut worst_behind: f32 = f32::MIN;
        for i in 0..3 * STEPS_PER_S {
            let inp = if hit.is_none() {
                cruise(&s, v)
            } else {
                VehicleInput::default()
            };
            let pre = hspeed(&s);
            let impact = tick(&spec, &mut s, inp, &c);
            assert_finite(&s);
            worst_behind = worst_behind.max(behind_and_gap(&s, &spec, &wall).0);
            if impact.hit.speed > 0.0 && hit.is_none() {
                hit = Some((i, impact, pre));
                after = [hspeed(&s), dot(xz(s.vel), wall.n)];
            }
            if hit.is_some() {
                nose_dip = nose_dip.min(s.forward()[1]);
            }
        }
        let (_, impact, before) = hit.expect("never reached the wall");
        let bump = impact.hit;
        println!(
            "{:15} head-on at {before:.1} m/s: closing {:.2} m/s at {:.2?}, {:.2} m/s after ({:+.2} off the wall), nose dips {:.1} deg",
            spec.id,
            bump.speed,
            bump.at,
            after[0],
            after[1],
            -nose_dip.asin().to_degrees()
        );
        assert!(worst_behind < 0.02, "{} passed the wall plane", spec.id);
        assert!(bump.speed > 0.9 * v, "closing {}", bump.speed);
        assert!(after[0] < 0.1 * before, "{} kept {} m/s", spec.id, after[0]);
        assert!(after[1] > 0.1, "{} not nudged back: {}", spec.id, after[1]);
        assert!(after[1] <= 0.45, "{} bounced back at {}", spec.id, after[1]);
        assert!(
            (bump.normal[0] - wall.n[0]).abs() < 1e-3 && (bump.normal[2] - wall.n[1]).abs() < 1e-3,
            "normal {:?}",
            bump.normal
        );
        assert!(
            bump.at[2] < -0.4 * spec.dims_m[0],
            "not the nose: {:?}",
            bump.at
        );
        assert!(nose_dip < -0.005, "{} springs did not rock", spec.id);
        assert!(
            s.up()[1] > 0.9999 && hspeed(&s) < 0.05,
            "{} did not settle",
            spec.id
        );
    }
}

#[test]
fn glancing_hit_yaws_away_and_keeps_speed() {
    let (_, c) = town();
    let angle = 20.0f32.to_radians();
    let v = 40.0 * MPH;
    // The car's nose corner meets the wall a quarter of the way along it.
    let (i, wall) = (0..c.walls.len())
        .find_map(|i| {
            let w = c.walls[i];
            let len = dot(sub(w.b, w.a), sub(w.b, w.a)).sqrt();
            if len < 16.0 {
                return None;
            }
            let t = norm(sub(w.b, w.a));
            let d = add(
                [-w.n[0] * angle.sin(), -w.n[1] * angle.sin()],
                t,
                angle.cos(),
            );
            let hit = add(add(w.a, t, 0.3 * len), w.n, 1.2);
            let start = add(hit, d, -14.0);
            let end = add(add(w.a, t, len + 4.0), w.n, 1.5);
            let lv = levels(&c, start, hit, 1.2);
            let y = lv[1][0];
            let level = lv.iter().all(|l| l.iter().all(|&v| v == y));
            let along = levels(&c, hit, end, 0.8);
            let level = level && along.iter().all(|l| l.iter().all(|&v| v == y));
            (level && clear(&c, start, hit, 1.3, Some(i)) && clear(&c, hit, end, 1.3, Some(i)))
                .then_some((i, w))
        })
        .expect("no long open wall in the test town");
    let t = norm(sub(wall.b, wall.a));
    let len = dot(sub(wall.b, wall.a), sub(wall.b, wall.a)).sqrt();
    let d = add(
        [-wall.n[0] * angle.sin(), -wall.n[1] * angle.sin()],
        t,
        angle.cos(),
    );
    let hit = add(add(wall.a, t, 0.3 * len), wall.n, 1.2);
    let start = add(hit, d, -14.0);
    println!("glancing wall {i}: {wall:?}");
    for spec in cars() {
        let y = c.level_at(start).0;
        let mut s = launched(&spec, [start[0], y, start[1]], heading_of(d), v);
        let mut hit_at = None;
        let mut before = 0.0;
        for k in 0..3 * STEPS_PER_S {
            let inp = if hit_at.is_none() {
                cruise(&s, v)
            } else {
                VehicleInput::default()
            };
            let pre = hspeed(&s);
            let impact = tick(&spec, &mut s, inp, &c);
            assert_finite(&s);
            if impact.contact && hit_at.is_none() {
                hit_at = Some(k);
                before = pre;
            }
            if let Some(h) = hit_at {
                if k == h + STEPS_PER_S / 2 {
                    break;
                }
            }
        }
        assert!(hit_at.is_some(), "{} missed the wall", spec.id);
        let kept = hspeed(&s) / before;
        let into = -dot(forward2(&s), wall.n);
        let travel = -dot(norm(xz(s.vel)), wall.n);
        println!(
            "{:15} glancing 20 deg at 40 mph: kept {:.0}% of {before:.1} m/s, heading into the wall {:.1} deg, travel {:.1} deg (were 20), yaw rate {:+.2} rad/s",
            spec.id,
            kept * 100.0,
            into.asin().to_degrees(),
            travel.asin().to_degrees(),
            s.ang_vel[1]
        );
        // Hands off, the fronts now hold their line instead of castering along the slide
        // (which set the car weaving after a steering tap at speed), so the scrape off the
        // wall costs a little more: 57% → 46–49% kept.
        assert!(kept >= 0.4, "{} kept {kept}: stopped", spec.id);
        assert!(kept <= 1.0, "{} gained speed: {kept}", spec.id);
        assert!(
            into < angle.sin() * 0.5,
            "{} did not yaw away: {into}",
            spec.id
        );
        assert!(
            travel < 0.25 * angle.sin(),
            "{} not deflected: {travel}",
            spec.id
        );
        assert!(s.up()[1] > 0.8);
    }
}

/// A straight stretch of curb with open asphalt before it and the open sidewalk, then the
/// yard's ground, for `post` m after it, crossed at `angle` from the road.
/// Returns the start point, the travel direction and the crossing point.
fn curb_run(
    place: &Place,
    c: &WorldCollider,
    angle: f32,
    pre: f32,
    post: f32,
) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let nodes = &place.roads.nodes;
    for e in &place.roads.edges {
        let a = nodes[e.a as usize].pos;
        let b = nodes[e.b as usize].pos;
        let len = dot(sub(b, a), sub(b, a)).sqrt();
        let along = norm(sub(b, a));
        for sigma in [1.0f32, -1.0] {
            let out = [along[1] * sigma, -along[0] * sigma];
            let d = add(
                [along[0] * angle.cos(), along[1] * angle.cos()],
                out,
                angle.sin(),
            );
            let mut s = 20.0;
            while s < len - 20.0 {
                let k = add(add(a, along, s), out, e.width_m * 0.5);
                s += 2.0;
                let (start, end) = (add(k, d, -pre), add(k, d, post));
                if !clear(c, start, end, 1.4, None) {
                    continue;
                }
                let ok = levels(c, start, end, 1.0).iter().all(|l| {
                    let first_up = l.iter().position(|&v| v != 0.0);
                    match first_up {
                        Some(j) if j > 0 => {
                            l[j..].iter().all(|&v| v == SIDEWALK_Y || v.abs() < 0.1)
                        }
                        _ => false,
                    }
                });
                if ok {
                    return (start, d, k);
                }
            }
        }
    }
    panic!("no open curb in the test town");
}

#[test]
fn slow_cars_mount_the_curb() {
    let (place, c) = town();
    let (start, d, _) = curb_run(&place, &c, 35.0f32.to_radians(), 7.0, 14.0);
    for (spec, v) in cars()
        .into_iter()
        .flat_map(|s| [(s.clone(), 3.0), (s, 20.0 * MPH)])
    {
        let mut s = launched(&spec, [start[0], 0.0, start[1]], heading_of(d), v);
        let mut peak_vy: f32 = 0.0;
        // Brakes once every wheel has been up on the sidewalk (it is narrower than a long
        // car's wheelbase, so not all at once).
        let mut up = [false; 4];
        let mut braking = false;
        for _ in 0..8 * STEPS_PER_S {
            for (u, w) in up.iter_mut().zip(&s.wheels) {
                *u |= w.grounded && w.contact[1] > 0.1;
            }
            braking |= up == [true; 4];
            let inp = if braking { stop(&s) } else { cruise(&s, v) };
            let impact = tick(&spec, &mut s, inp, &c);
            assert_finite(&s);
            assert!(!impact.contact, "{} hit something", spec.id);
            assert!(!impact.curb_kick, "{} kicked at {v} m/s", spec.id);
            peak_vy = peak_vy.max(s.vel[1]);
        }
        let ys: Vec<f32> = s.wheels.iter().map(|w| w.contact[1]).collect();
        println!(
            "{:15} curb at {v:.1} m/s: peak vy {peak_vy:.2} m/s, wheels rest at {ys:.3?}, speed {:.3}",
            spec.id,
            hspeed(&s)
        );
        assert!(braking, "{} never got up", spec.id);
        // At rest on the sidewalk or on the yard past it.
        for w in &s.wheels {
            assert!(w.grounded && w.contact[1] > -0.1, "{ys:?}");
        }
        // The brake lets go under 0.3 m/s; a car half off the sidewalk's back creeps on.
        assert!(hspeed(&s) < 0.35);
        assert!(s.up()[1] > 0.99);
    }
}

#[test]
fn fast_cars_bump_over_the_curb() {
    let (place, c) = town();
    let (start, d, _) = curb_run(&place, &c, 35.0f32.to_radians(), 7.0, 45.0);
    for (spec, v) in cars()
        .into_iter()
        .flat_map(|s| [(s.clone(), 15.0), (s, 45.0 * MPH)])
    {
        let mut s = launched(&spec, [start[0], 0.0, start[1]], heading_of(d), v);
        let mut kicked_at = None;
        let mut bump = world::Bump::default();
        let mut peak_vy: f32 = 0.0;
        for i in 0..4 * STEPS_PER_S {
            let inp = if kicked_at.is_some() {
                stop(&s)
            } else {
                cruise(&s, v)
            };
            let impact = tick(&spec, &mut s, inp, &c);
            assert_finite(&s);
            assert!(!impact.contact, "{} hit something", spec.id);
            if impact.curb_kick && kicked_at.is_none() {
                kicked_at = Some(i);
                bump = impact.curb;
            }
            if let Some(k) = kicked_at {
                if i < k + STEPS_PER_S / 2 {
                    peak_vy = peak_vy.max(s.vel[1]);
                }
            }
        }
        println!(
            "{:15} curb at {v:.1} m/s: bump {:.1} m/s at {:.2?}, peak vy {peak_vy:.2} m/s, final vy {:+.3} m/s, up.y {:.4}, speed {:.2}",
            spec.id,
            bump.speed,
            bump.at,
            s.vel[1],
            s.up()[1],
            hspeed(&s)
        );
        assert!(kicked_at.is_some(), "{} was not kicked", spec.id);
        assert!(bump.speed > world::collide::CURB_CLIMB_MPS && bump.normal == [0.0, 1.0, 0.0]);
        assert!(bump.at[2] < 0.0, "a front wheel hits first: {:?}", bump.at);
        assert!(peak_vy > 0.5, "{} peak vy {peak_vy}", spec.id);
        assert!(s.vel[1].abs() < 0.05, "{} still bouncing", spec.id);
        assert!(s.wheels.iter().all(|w| w.grounded));
        assert!(s.up()[1] > 0.99);
    }
}

#[test]
fn rolled_car_on_the_curb_rests_and_rights() {
    // The sim's body-corner ground contacts carry a rolled car; on the collider they read
    // the curb's two levels.
    let (place, c) = town();
    let (_, d, k) = curb_run(&place, &c, 35.0f32.to_radians(), 7.0, 14.0);
    for spec in cars() {
        let mut s = VehicleState::spawn(&spec, [k[0], 1.2, k[1]], heading_of(d));
        s.rot = vehicle_roof_down(s.rot);
        let mut righted = false;
        for _ in 0..15 * STEPS_PER_S {
            tick(&spec, &mut s, VehicleInput::default(), &c);
            assert_finite(&s);
            for p in body_corners(&s, &spec) {
                let floor = c.level_at(xz(p)).0;
                assert!(
                    p[1] > floor - 0.1,
                    "{} sank into the ground at {p:?}",
                    spec.id
                );
            }
            righted |= s.up()[1] > 0.95;
        }
        let speed = (s.vel[0].powi(2) + s.vel[1].powi(2) + s.vel[2].powi(2)).sqrt();
        println!(
            "{:15} rolled on the curb: righted {righted}, rests at up.y {:.4}, {speed:.3} m/s",
            spec.id,
            s.up()[1]
        );
        assert!(
            righted && s.up()[1] > 0.98 && speed < 0.05,
            "{} did not settle",
            spec.id
        );
    }
}

/// `rot` followed by a half turn about the body's forward axis: on its roof.
fn vehicle_roof_down(rot: [f32; 4]) -> [f32; 4] {
    let (a, b) = (rot, [0.0f32, 0.0, 1.0, 0.0]);
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

#[test]
fn lamp_posts_stop_the_car() {
    let (place, c) = town();
    let v = 30.0 * MPH;
    // An arterial lamp, approached square across the road with nothing else in the way.
    let nodes = &place.roads.nodes;
    let (lamp, d) = c
        .posts
        .iter()
        .filter(|p| p.kind == PropKind::StreetLight)
        .find_map(|p| {
            let e = place.roads.edges.iter().find(|e| {
                let (a, b) = (nodes[e.a as usize].pos, nodes[e.b as usize].pos);
                e.width_m > 12.0 && (seg_dist(p.c, a, b) - (e.width_m * 0.5 + 0.45)).abs() < 0.01
            })?;
            let (a, b) = (nodes[e.a as usize].pos, nodes[e.b as usize].pos);
            let along = norm(sub(b, a));
            let side = [-along[1], along[0]];
            let d = if dot(sub(p.c, a), side) > 0.0 {
                side
            } else {
                [-side[0], -side[1]]
            };
            let (from, to) = (add(p.c, d, -9.0), add(p.c, d, -0.3));
            let others = c
                .posts
                .iter()
                .filter(|q| q.c != p.c)
                .all(|q| seg_dist(q.c, from, to) > 1.4 + q.r);
            let boxes = c.boxes.iter().all(|x| seg_dist(x.c, from, to) > 3.8);
            (others && boxes).then_some((*p, d))
        })
        .expect("no open lamp post");
    for spec in cars() {
        let start = add(lamp.c, d, -(0.5 * spec.dims_m[0] + 5.0));
        let mut s = launched(&spec, [start[0], 0.0, start[1]], heading_of(d), v);
        let mut hit = false;
        let mut closest = f32::MAX;
        for _ in 0..3 * STEPS_PER_S {
            let inp = if hit {
                VehicleInput::default()
            } else {
                cruise(&s, v)
            };
            hit |= tick(&spec, &mut s, inp, &c).contact;
            assert_finite(&s);
            // The lamp stays in front of the nose: never inside the body.
            let ahead = dot(sub(lamp.c, xz(s.pos)), forward2(&s));
            closest = closest.min(ahead - 0.5 * spec.dims_m[0]);
        }
        println!(
            "{:15} lamp at 30 mph: closest nose-to-pole-center {closest:.3} m, final speed {:.3} m/s",
            spec.id,
            hspeed(&s)
        );
        assert!(hit, "{} missed the lamp", spec.id);
        assert!(closest > 0.0, "{} tunneled into the lamp", spec.id);
        assert!(hspeed(&s) < 0.2, "{} did not stop", spec.id);
    }
}

#[test]
fn parked_cars_rock_and_stay_put() {
    let (_, c) = town();
    let v = 5.0;
    // A parked car approached square on a side or an end across level, open ground.
    let (i, d, extent) = c
        .boxes
        .iter()
        .enumerate()
        .filter(|(_, b)| matches!(b.kind, PropKind::ParkedCar { .. }))
        .find_map(|(i, b)| {
            let side = [-b.u[1], b.u[0]];
            let faces = [
                (side, b.half[1]),
                ([-side[0], -side[1]], b.half[1]),
                (b.u, b.half[0]),
                ([-b.u[0], -b.u[1]], b.half[0]),
            ];
            faces.into_iter().find_map(|(n, e)| {
                let (from, to) = (add(b.c, n, e + 6.5), add(b.c, n, e + 0.3));
                let lv = levels(&c, from, to, 1.0);
                let y0 = lv[1][0];
                let level = lv.iter().all(|l| l.iter().all(|&y| y == y0));
                let walls = c
                    .walls
                    .iter()
                    .all(|w| seg_seg_dist(from, to, w.a, w.b) > 1.4);
                let posts = c.posts.iter().all(|p| seg_dist(p.c, from, to) > 1.4 + p.r);
                let boxes = c
                    .boxes
                    .iter()
                    .enumerate()
                    .all(|(k, x)| k == i || seg_dist(x.c, from, to) > 3.8);
                (level && walls && posts && boxes).then_some((i, [-n[0], -n[1]], e))
            })
        })
        .expect("no open parked car");
    let parked = c.boxes[i];
    for spec in cars() {
        let start = add(parked.c, d, -(extent + 0.5 * spec.dims_m[0] + 3.0));
        let y = c.level_at(start).0;
        let mut s = launched(&spec, [start[0], y, start[1]], heading_of(d), v);
        let mut rocking = world::collide::Rocking::default();
        let mut knocked = None;
        let mut peak: f32 = 0.0;
        let mut closest = f32::MAX;
        let before = allocations();
        for k in 0..4 * STEPS_PER_S {
            let inp = if knocked.is_some() {
                stop(&s)
            } else {
                cruise(&s, v)
            };
            let impact = tick(&spec, &mut s, inp, &c);
            assert_finite(&s);
            rocking.note(&impact, &c);
            rocking.step();
            if impact.parked.is_some() && knocked.is_none() {
                assert_eq!(impact.parked, Some(i as u32), "{} hit another box", spec.id);
                knocked = Some(k);
            }
            if let Some(t) = rocking.tilt_at(parked.c) {
                peak = peak.max(t[0].abs().max(t[1].abs()));
                // Toward the way the player was going.
                if knocked == Some(k) {
                    assert!(t[0] * d[0] + t[1] * d[1] > 0.0, "{t:?}");
                }
            }
            let ahead = dot(sub(parked.c, xz(s.pos)), forward2(&s));
            closest = closest.min(ahead - 0.5 * spec.dims_m[0] - extent);
        }
        assert_eq!(allocations() - before, 0, "{} allocated", spec.id);
        println!(
            "{:15} parked car at {v} m/s: sways {:.1} deg, nose stops {closest:+.3} m from its side, settled {}",
            spec.id,
            peak.to_degrees(),
            rocking.tilt_at(parked.c).is_none()
        );
        assert!(knocked.is_some(), "{} missed the parked car", spec.id);
        assert!(peak > 0.005, "{} barely rocked it", spec.id);
        assert!(closest > -0.05, "{} drove into it", spec.id);
        assert!(
            rocking.tilt_at(parked.c).is_none(),
            "still rocking after 4 s"
        );
        assert_eq!(c.boxes[i], parked, "it stays where it was");
    }
}

#[test]
fn walls_hold_at_seventy_meters_per_second() {
    let (_, c) = town();
    let (_, wall) = open_wall(&c, 6.0, 14.0);
    let mid = add(wall.a, sub(wall.b, wall.a), 0.5);
    let spec = load(GANNET);
    for v in [40.0, 70.0] {
        let start = add(mid, wall.n, 1.0 + 0.5 * spec.dims_m[0]);
        let y = c.level_at(start).0;
        let mut s = VehicleState::spawn(
            &spec,
            [start[0], y, start[1]],
            heading_of([-wall.n[0], -wall.n[1]]),
        );
        let f = s.forward();
        s.vel = [f[0] * v, 0.0, f[2] * v];
        let mut worst: f32 = f32::MIN;
        for _ in 0..STEPS_PER_S {
            let before = hspeed(&s);
            tick(&spec, &mut s, VehicleInput::default(), &c);
            assert_finite(&s);
            worst = worst.max(behind_and_gap(&s, &spec, &wall).0);
            assert!(
                hspeed(&s) <= before,
                "sped up at {v} m/s: {before} -> {}",
                hspeed(&s)
            );
        }
        println!("gannet_gt     wall at {v} m/s: deepest {worst:+.4} m");
        assert!(worst < 0.02, "passed the wall at {v} m/s: {worst}");
    }
}

#[test]
fn parked_on_the_strip_stays_put() {
    let (_, c) = town();
    for spec in cars() {
        // The east-west arterial through the commercial strip, eastbound lane.
        let mut s = VehicleState::spawn(&spec, [150.0, 0.0, 3.5], heading_of([1.0, 0.0]));
        let idle = VehicleInput::default();
        for _ in 0..2 * STEPS_PER_S {
            tick(&spec, &mut s, idle, &c);
        }
        let settled = s.pos;
        let mut worst_v: f32 = 0.0;
        for _ in 0..10 * STEPS_PER_S {
            assert!(!tick(&spec, &mut s, idle, &c).contact);
            worst_v = worst_v.max((s.vel[0].powi(2) + s.vel[1].powi(2) + s.vel[2].powi(2)).sqrt());
        }
        let moved = ((s.pos[0] - settled[0]).powi(2) + (s.pos[2] - settled[2]).powi(2)).sqrt();
        println!(
            "{:15} hands-off on the strip: moved {moved:.2e} m, worst {worst_v:.2e} m/s",
            spec.id
        );
        assert!(moved < 1e-3 && worst_v < 0.01, "{} moved {moved}", spec.id);
        assert!(s.wheels.iter().all(|w| w.grounded));
    }
}

/// From the middle of a street, square toward a house front: over the curb, across the
/// yard, into the wall. Returns the start and the direction.
fn yard_run(c: &WorldCollider) -> ([f32; 2], [f32; 2]) {
    // Walls nearest the first block's east street first, so the pick does not depend on
    // the order of the Place's tables.
    const NEAR: [f32; 2] = [-300.0, -380.0];
    let mut order: Vec<usize> = (0..c.walls.len()).collect();
    let d2 = |i: usize| {
        let w = &c.walls[i];
        let m = add(w.a, sub(w.b, w.a), 0.5);
        let v = sub(m, NEAR);
        dot(v, v)
    };
    order.sort_by(|&a, &b| d2(a).total_cmp(&d2(b)));
    for i in order {
        let w = &c.walls[i];
        let len = dot(sub(w.b, w.a), sub(w.b, w.a)).sqrt();
        if len < 6.0 {
            continue;
        }
        let mid = add(w.a, sub(w.b, w.a), 0.5);
        // Walk out from the wall to the first drop to the asphalt.
        let Some(k) = (1..120)
            .map(|k| k as f32 * 0.25)
            .find(|&t| c.level_at(add(mid, w.n, t)).0 == 0.0)
        else {
            continue;
        };
        let start = add(mid, w.n, k + 5.5);
        let lv = levels(c, add(mid, w.n, 0.1), add(mid, w.n, k + 8.0), 1.0);
        let ok = lv.iter().all(|l| {
            let j = l.iter().position(|&v| v == 0.0);
            matches!(j, Some(j) if j > 0 && l[..j].iter().all(|&v| v == SIDEWALK_Y || v.abs() < 0.1) && l[j..].iter().all(|&v| v == 0.0))
        });
        if ok && clear(c, add(mid, w.n, 0.1), add(mid, w.n, k + 8.0), 1.4, Some(i)) {
            return (start, [-w.n[0], -w.n[1]]);
        }
    }
    panic!("no open front yard");
}

fn scripted(
    spec: &VehicleSpec,
    c: &WorldCollider,
    start: [f32; 2],
    d: [f32; 2],
) -> (u64, f32, f32) {
    let mut s = VehicleState::spawn(spec, [start[0], 0.0, start[1]], heading_of(d));
    // Speed when a wheel first stood on the sidewalk, and the hardest hit.
    let (mut mounted_at, mut hit) = (0.0f32, 0.0f32);
    for i in 0..10 * STEPS_PER_S {
        let t = i as f32 * DT;
        let inp = if t < 6.0 {
            input(0.7, 0.0)
        } else {
            input(0.0, 0.6)
        };
        hit = hit.max(tick(spec, &mut s, inp, c).hit.speed);
        if mounted_at == 0.0 && s.wheels.iter().any(|w| w.grounded && w.contact[1] > 0.1) {
            mounted_at = hspeed(&s);
        }
        assert_finite(&s);
    }
    (s.hash(), mounted_at, hit)
}

#[test]
fn scripted_drive_is_deterministic_and_pinned() {
    // Pinned hashes of the 10 s drive over a curb into a house. A deliberate change to the
    // sim, the collider, a spec or the town moves them: run
    // `cargo test -p world --test collide scripted -- --nocapture`, copy the printed hashes
    // here, and commit that on its own with the reason.
    const PINNED: [u64; 2] = [0x1378_7662_b00f_a2b4, 0xb4f2_5ec4_1fb2_9148];
    let (_, c) = town();
    let (start, d) = yard_run(&c);
    let mut hashes = [0u64; 2];
    for (k, spec) in cars().iter().enumerate() {
        let (h, mounted, hit) = scripted(spec, &c, start, d);
        println!(
            "{:15} scripted {h:#018x}: up the curb at {mounted:.1} m/s, into the wall at {hit:.1} m/s",
            spec.id
        );
        assert!(
            mounted > 0.0 && hit > 1.0,
            "{}: curb {mounted}, wall {hit}",
            spec.id
        );
        assert_eq!(
            h,
            scripted(spec, &c, start, d).0,
            "{} not deterministic",
            spec.id
        );
        hashes[k] = h;
    }
    assert_eq!(hashes, PINNED, "scripted hashes moved (gannet, homestead)");
}

#[test]
fn probe_and_resolve_do_not_allocate() {
    let (_, c) = town();
    let (start, d) = yard_run(&c);
    for spec in cars() {
        let mut s = VehicleState::spawn(&spec, [start[0], 0.0, start[1]], heading_of(d));
        let before = allocations();
        for _ in 0..5 * STEPS_PER_S {
            tick(&spec, &mut s, input(0.7, 0.0), &c);
        }
        assert_eq!(allocations() - before, 0, "{} allocated", spec.id);
    }
}

/// The test town's collider with a graded hill 400 m west of it: flat terrain at `y = 0`
/// south of `z_foot`, rising at `grade` (rise over run) northward (toward `-z`) beyond it.
/// Returns the collider and `[x, z]` of the middle of the foot.
fn hill(grade: f32) -> (WorldCollider, [f32; 2]) {
    let (_, mut c) = town();
    let (cell, n) = (2.0, 101);
    let origin = [c.origin[0] - 500.0, c.origin[1]];
    let foot = [origin[0] + 100.0, origin[1] + 100.0];
    let mut heights = Vec::with_capacity(n * n);
    for iz in 0..n {
        let z = origin[1] + iz as f32 * cell;
        for _ in 0..n {
            heights.push((foot[1] - z).max(0.0) * grade);
        }
    }
    c.terrain = world::TerrainGrid {
        origin,
        cell,
        w: n,
        h: n,
        heights,
        flip: vec![0; (n - 1) * (n - 1)],
        water_level: -100.0,
    };
    (c, foot)
}

/// Drives at `mps` onto `c`'s hill from 20 m short of `foot`, `yaw_deg` off its fall line,
/// holding that speed for 10 s (full throttle once the hill slows it). Returns the worst
/// height of the center of mass over its ride height above the ground under it, m, and
/// the worst speed, m/s.
fn hill_run(
    spec: &VehicleSpec,
    c: &WorldCollider,
    foot: [f32; 2],
    mps: f32,
    yaw_deg: f32,
) -> (f32, f32) {
    let yaw = yaw_deg.to_radians();
    let back = [yaw.sin(), yaw.cos()];
    let start = add(foot, back, 20.0);
    let mut s = launched(spec, [start[0], 0.0, start[1]], yaw, mps);
    let (mut high, mut fast) = (f32::MIN, 0.0f32);
    for _ in 0..10 * STEPS_PER_S {
        let inp = cruise(&s, mps);
        tick(spec, &mut s, inp, c);
        assert_finite(&s);
        let ground = c.ground_at(xz(s.pos)).y;
        high = high.max(s.pos[1] - ground - spec.cg_height_m);
        let v = s.vel;
        fast = fast.max((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt());
    }
    (high, fast)
}

#[test]
fn steep_hills_do_not_launch_the_car() {
    let (c, foot) = hill(1.0);
    let mut bad = Vec::new();
    for spec in cars() {
        for &mps in &[10.0, 20.0, 30.0] {
            for &yaw in &[0.0, 30.0] {
                let (high, fast) = hill_run(&spec, &c, foot, mps, yaw);
                println!(
                    "{:15} 45° hill at {mps:2} m/s, {yaw:2}° off the fall line: {high:+7.2} m up, {fast:6.1} m/s",
                    spec.id
                );
                if high >= 2.0 || fast >= mps + 2.0 {
                    bad.push((spec.id.clone(), mps, yaw, high, fast));
                }
            }
        }
    }
    assert!(bad.is_empty(), "launched off the hill: {bad:?}");
}

/// A kinematic NPC car as `traffic` moves one (`Traffic::shove`), on flat ground: a box
/// going its way at `speed` with a `slide` off it that dies at 8 m/s²; a knock of half a
/// meter per second or more has it brake at 8 m/s² too. Its spin dies at 3 rad/s².
struct Npc {
    c: [f32; 2],
    heading: f32,
    speed: f32,
    slide: [f32; 2],
    spin: f32,
    braking: bool,
}

impl Npc {
    fn new(c: [f32; 2], heading: f32, speed: f32) -> Npc {
        Npc {
            c,
            heading,
            speed,
            slide: [0.0; 2],
            spin: 0.0,
            braking: false,
        }
    }

    fn dir(&self) -> [f32; 2] {
        [-self.heading.sin(), -self.heading.cos()]
    }

    fn vel(&self) -> [f32; 2] {
        add(self.slide, self.dir(), self.speed)
    }

    fn shove(&mut self, dv: [f32; 2], dspin: f32) {
        let along = dot(dv, self.dir());
        let speed = (self.speed + along).max(0.0);
        self.slide = add(add(self.slide, dv, 1.0), self.dir(), self.speed - speed);
        self.speed = speed;
        self.spin += dspin;
        self.braking |= dot(dv, dv).sqrt() >= 0.5;
    }

    fn other(&self) -> OtherCar {
        OtherCar {
            body: BoxSolid {
                c: self.c,
                u: self.dir(),
                half: [2.3, 0.9],
                y0: 0.25,
                y1: 1.35,
                kind: PropKind::ParkedCar { color: 0 },
                lot: world::collide::NO_LOT,
            },
            vel: self.vel(),
            spin: self.spin,
            mass_kg: 1300.0,
        }
    }

    fn step(&mut self) {
        if self.braking {
            self.speed = (self.speed - 8.0 * DT).max(0.0);
        }
        let v = dot(self.slide, self.slide).sqrt();
        let k = if v > 8.0 * DT {
            (v - 8.0 * DT) / v
        } else {
            0.0
        };
        self.slide = [self.slide[0] * k, self.slide[1] * k];
        let s = self.spin.abs() - 3.0 * DT;
        self.spin = if s > 0.0 { s * self.spin.signum() } else { 0.0 };
        self.c = add(self.c, self.vel(), DT);
        self.heading += self.spin * DT;
    }

    fn ground_speed(&self) -> f32 {
        let v = self.vel();
        dot(v, v).sqrt()
    }
}

/// Brakes to a standstill whichever way the car rolls, and holds it there.
fn halt(s: &VehicleState) -> VehicleInput {
    let mut inp = if s.speed_mps > 0.3 {
        input(0.0, 1.0)
    } else if s.speed_mps < -0.3 {
        input(1.0, 0.0)
    } else {
        VehicleInput::default()
    };
    inp.handbrake = s.speed_mps.abs() <= 0.3;
    inp
}

/// Whether the player's car's footprint (its length and width, flat) overlaps `npc`'s.
fn overlaps(s: &VehicleState, spec: &VehicleSpec, npc: &Npc) -> bool {
    let f = forward2(s);
    let r = [-f[1], f[0]];
    let (hl, hw) = (0.5 * spec.dims_m[0], 0.5 * spec.dims_m[1]);
    let u = npc.dir();
    let v = [-u[1], u[0]];
    let d = sub(npc.c, xz(s.pos));
    [f, r, u, v].iter().all(|&n| {
        let ra = hl * dot(f, n).abs() + hw * dot(r, n).abs();
        let rb = 2.3 * dot(u, n).abs() + 0.9 * dot(v, n).abs();
        dot(d, n).abs() < ra + rb
    })
}

/// What a run of the player's car against one NPC car saw.
#[derive(Debug, Default)]
struct CarRun {
    hits: usize,
    first: f32,
    /// Largest change one hit made to the NPC's speed and spin, and to the player's speed.
    npc_dv: f32,
    npc_dspin: f32,
    player_dv: f32,
    overlaps: usize,
    max_up: f32,
    max_rise: f32,
    max_spin: f32,
    /// Fastest either car went backward against the way it was going at the start, m/s.
    player_back: f32,
    npc_back: f32,
}

/// Steps the player's car (driven by `drive`) and `npc` together for `secs` on flat
/// ground, meeting them after every step as the game does.
fn car_run(
    spec: &VehicleSpec,
    s: &mut VehicleState,
    npc: &mut Npc,
    secs: usize,
    mut drive: impl FnMut(&VehicleState, bool) -> VehicleInput,
) -> CarRun {
    let flat = FlatGround {
        y: 0.0,
        friction: 1.0,
    };
    let y0 = s.pos[1];
    let (f0, d0) = (forward2(s), npc.dir());
    let mut run = CarRun::default();
    for _ in 0..secs * STEPS_PER_S {
        let inp = drive(s, run.hits > 0);
        step(spec, s, &inp, &Assists::default(), &flat);
        let before = s.vel;
        if let Some(h) = hit_car(s, spec, &npc.other()) {
            if h.bump.speed > 0.0 {
                if run.hits == 0 {
                    run.first = h.bump.speed;
                }
                run.hits += 1;
                npc.shove(h.dv, h.dspin);
                run.npc_dv = run.npc_dv.max(dot(h.dv, h.dv).sqrt());
                run.npc_dspin = run.npc_dspin.max(h.dspin.abs());
                let dv = sub(xz(s.vel), xz(before));
                run.player_dv = run.player_dv.max(dot(dv, dv).sqrt());
            }
        }
        // As the game leaves them: the traffic never moves a car into the player's.
        run.overlaps += usize::from(overlaps(s, spec, npc));
        npc.step();
        assert_finite(s);
        run.max_up = run.max_up.max(s.vel[1].abs());
        run.max_rise = run.max_rise.max(s.pos[1] - y0);
        run.max_spin = run.max_spin.max(npc.spin.abs());
        run.player_back = run.player_back.max(-dot(xz(s.vel), f0));
        run.npc_back = run.npc_back.max(-dot(npc.vel(), d0));
    }
    run
}

/// Head-on with each car at 15, 30 and 50 km/h against a 1300 kg NPC car: both stop, never
/// overlapping, and neither is thrown back: the oncoming car's approach is stopped before
/// any push away is capped, so the player's car is not left to take the whole exchange.
/// That holds while the NPC car weighs no more than the player's: against a heavier one
/// the player's car still takes its share of the momentum and is thrown back (a 1250 kg
/// car by a 1900 kg one at 1.1-1.6 m/s; a 900 kg car up to 4.2 m/s, about 60% of what
/// the full exchange would give).
#[test]
fn head_ons_stop_both_and_throw_nobody_back() {
    for spec in cars() {
        for kmh in [15.0, 30.0, 50.0] {
            let v = kmh / 3.6;
            let mut s = launched(&spec, [0.0; 3], 0.0, v);
            let mut npc = Npc::new([0.0, -14.0], std::f32::consts::PI, v);
            let run = car_run(&spec, &mut s, &mut npc, 4, |s, hit| {
                if hit {
                    halt(s)
                } else {
                    cruise(s, v)
                }
            });
            eprintln!(
                "{}: head-on at {kmh} km/h each {run:?}, after {:.2} / {:.2} m/s",
                spec.id,
                hspeed(&s),
                npc.ground_speed()
            );
            assert!(run.hits > 0 && (run.first - 2.0 * v).abs() < 1.0, "{run:?}");
            assert_eq!(run.overlaps, 0);
            assert!(run.player_dv <= 1.2 * 2.0 * v + 0.2, "{run:?}");
            assert!(
                run.player_back < 1.0 && run.npc_back < 1.0,
                "thrown back: {run:?}"
            );
            assert!(hspeed(&s) < 0.3 && npc.ground_speed() < 0.3, "still moving");
            assert!(run.max_up < 0.5 && run.max_rise < 0.1, "{run:?}");
        }
    }
}

/// A plane rising `grade` per meter toward `-z`.
struct Slope {
    grade: f32,
}

impl Slope {
    fn y(&self, x: f32, z: f32) -> f32 {
        let _ = x;
        -self.grade * z
    }
}

impl vehicle::Ground for Slope {
    fn probe(&self, o: [f32; 3], d: [f32; 3], max_len: f32) -> Option<vehicle::Hit> {
        // Plane y + grade z = 0.
        let den = d[1] + self.grade * d[2];
        if den > -1e-6 {
            return None;
        }
        let t = -(o[1] + self.grade * o[2]) / den;
        if t > max_len {
            return None;
        }
        let l = (1.0 + self.grade * self.grade).sqrt();
        Some(vehicle::Hit {
            t: t.max(0.0),
            normal: [0.0, 1.0 / l, self.grade / l],
            friction: 1.0,
        })
    }
}

/// Uphill at 20 m/s into a car standing in the lane, on 8, 12 and 15% grades: the hit
/// stops the climb too, so the car never rises off the slope (the hill-launch lesson: the
/// contact normal is level, the ground is not).
#[test]
fn uphill_hits_do_not_lift_the_car() {
    for spec in cars() {
        for grade in [0.08, 0.12, 0.15] {
            let ground = Slope { grade };
            let mut s = VehicleState::spawn(&spec, [0.0; 3], 0.0);
            let v = 20.0;
            let mut guard = 0;
            while s.speed_mps < v {
                step(
                    &spec,
                    &mut s,
                    &input(1.0, 0.0),
                    &Assists::default(),
                    &ground,
                );
                guard += 1;
                assert!(
                    guard < 60 * STEPS_PER_S,
                    "{} never reached {v} m/s",
                    spec.id
                );
            }
            let f = forward2(&s);
            let ahead = 0.5 * spec.dims_m[0] + 2.3 + 3.0;
            let c = add(xz(s.pos), f, ahead);
            let gy = ground.y(c[0], c[1]);
            let mut npc = Npc::new(c, heading_of(f), 0.0);
            let height = |s: &VehicleState| s.pos[1] - ground.y(s.pos[0], s.pos[2]);
            let mut before = height(&s);
            let (mut hit, mut rise, mut up) = (false, 0.0f32, 0.0f32);
            for _ in 0..3 * STEPS_PER_S {
                let inp = if hit { halt(&s) } else { cruise(&s, v) };
                step(&spec, &mut s, &inp, &Assists::default(), &ground);
                let mut other = npc.other();
                other.body.y0 += gy;
                other.body.y1 += gy;
                if let Some(h) = hit_car(&mut s, &spec, &other) {
                    if h.bump.speed > 0.0 {
                        hit = true;
                        npc.shove(h.dv, h.dspin);
                    }
                }
                npc.step();
                assert_finite(&s);
                if hit {
                    rise = rise.max(height(&s) - before);
                    up = up.max(s.vel[1]);
                } else {
                    before = height(&s);
                }
            }
            eprintln!(
                "{}: uphill at {:.0}% into a standing car: rose {rise:.3} m, up at most \
                 {up:.2} m/s",
                spec.id,
                grade * 100.0
            );
            assert!(hit, "never reached the car");
            assert!(rise < 0.05, "rose {rise} m at {grade}");
        }
    }
}

/// A hard hit, 100 km/h into a car standing in the lane: a thud. The NPC car is shoved at
/// most 4 m/s and yaws less than its cap; the player's car stops against it and is never
/// lifted (no launch), and the two never overlap.
#[test]
fn a_hundred_into_a_standing_car_is_a_thud_not_a_launch() {
    for spec in cars() {
        let v = 100.0 / 3.6;
        let mut s = launched(&spec, [0.0; 3], 0.0, v);
        let mut npc = Npc::new([0.6, -20.0], 0.2, 0.0);
        let run = car_run(&spec, &mut s, &mut npc, 3, |s, hit| {
            if hit {
                halt(s)
            } else {
                cruise(s, v)
            }
        });
        eprintln!(
            "{}: 100 km/h {run:?}, after {:.2} / {:.2} m/s",
            spec.id,
            hspeed(&s),
            npc.ground_speed()
        );
        assert!(run.hits > 0 && run.first > 20.0, "{run:?}");
        assert_eq!(run.overlaps, 0);
        assert!(
            run.npc_dv <= 4.0 + 1e-3 && run.npc_dspin <= 0.6 + 1e-3,
            "{run:?}"
        );
        assert!(run.max_spin <= 0.6 + 1e-3, "{run:?}");
        assert!(run.max_up < 1.0 && run.max_rise < 0.15, "launched: {run:?}");
        assert!(hspeed(&s) < 0.5, "{} m/s after", hspeed(&s));
    }
}

/// A side swipe: running alongside at 10 m/s, the player's car drifts into the NPC car at
/// 1.5 m/s. Both keep going nearly as fast and neither turns more than 0.02 rad.
#[test]
fn side_swipe_lets_both_drive_on() {
    for spec in cars() {
        let v = 10.0;
        let mut s = launched(&spec, [0.0; 3], 0.0, v);
        s.vel[0] = 1.5;
        let mut npc = Npc::new([2.2, -0.5], 0.0, v);
        // A touch of steer holds the drift: the front wheels no longer caster along a
        // sideways shove, so the tires alone would stop it short of the NPC.
        let run = car_run(&spec, &mut s, &mut npc, 2, |s, hit| {
            let mut inp = cruise(s, v);
            if !hit {
                inp.steer = 0.06;
            }
            inp
        });
        let yaw = heading_of(forward2(&s));
        eprintln!(
            "{}: side swipe {run:?}, after {:.2} / {:.2} m/s, yaw {yaw:.3} / {:.3}",
            spec.id,
            hspeed(&s),
            npc.ground_speed(),
            npc.heading
        );
        assert!(run.hits > 0 && run.first < 2.0, "{run:?}");
        assert_eq!(run.overlaps, 0);
        assert!(
            hspeed(&s) > 0.8 * v && npc.ground_speed() > 0.8 * v,
            "{run:?}"
        );
        // About twice what is measured (0.006 and 0.008 rad).
        assert!(
            npc.heading.abs() < 0.02 && yaw.abs() < 0.02,
            "{yaw} {}",
            npc.heading
        );
        assert!(run.max_up < 0.5 && run.max_rise < 0.1, "{run:?}");
    }
}

/// The steps kept cell by cell are the place's steps within a wheel's radius of each cell,
/// in the same order, and a collider that finds them late (as the app's does, round the
/// car) keeps the same ones: nothing a wheel can feel changes.
#[test]
fn a_cells_steps_are_the_places_steps_near_it() {
    use world::collide::{CELL_M, STEP_SLOTS};
    let place = Place::test_grid();
    let g = grammar();
    let c = WorldCollider::build(&place, &g);
    let all = c.all_steps();
    assert!(all.len() > 1000, "{} steps", all.len());
    let r = vehicle::sim::WHEEL_RADIUS_M;
    let cell = |v: f32, k: usize| ((v - c.origin[k]) / CELL_M).floor();
    let center = |x: u32, z: u32| {
        [
            c.origin[0] + (x as f32 + 0.5) * CELL_M,
            c.origin[1] + (z as f32 + 0.5) * CELL_M,
        ]
    };
    for z in 0..c.cells[1] {
        for x in 0..c.cells[0] {
            let (xf, zf) = (x as f32, z as f32);
            let want: Vec<_> = all
                .iter()
                .filter(|s| {
                    let lo = [s.a[0].min(s.b[0]) - r, s.a[1].min(s.b[1]) - r];
                    let hi = [s.a[0].max(s.b[0]) + r, s.a[1].max(s.b[1]) + r];
                    cell(lo[0], 0) <= xf
                        && xf <= cell(hi[0], 0)
                        && cell(lo[1], 1) <= zf
                        && zf <= cell(hi[1], 1)
                })
                .copied()
                .collect();
            assert_eq!(
                c.kept_steps(center(x, z)),
                Some(&want[..]),
                "cell ({x}, {z})"
            );
        }
    }

    // Found late, a few cells at a time, with fewer slots than the town has cells.
    let plan = world::ChunkPlan::new(&place, &world::Palette::socal_1985(), &g);
    let mut lazy = WorldCollider::with_plan(&place, &g, &plan);
    assert!(lazy == c, "the cache is not part of the collider");
    assert!((c.cells[0] * c.cells[1]) as usize > STEP_SLOTS);
    let mid = center(c.cells[0] / 2, c.cells[1] / 2);
    assert!(lazy.kept_steps(mid).is_none());
    // A wheel over a cell not warmed yet rests where it does once it is.
    assert_eq!(lazy.ground_at(mid), c.ground_at(mid));
    assert_eq!(lazy.warm_steps(mid, 40.0, 3), 3);
    while lazy.warm_steps(mid, 40.0, 5) > 0 {}
    assert_eq!(lazy.kept_steps(mid), c.kept_steps(mid));
    // Warming the whole town one row at a time reuses the slots: what is kept is right,
    // and the first cells have made way.
    for z in 0..c.cells[1] {
        for x in 0..c.cells[0] {
            let p = center(x, z);
            lazy.warm_steps(p, 1.0, usize::MAX);
            assert_eq!(lazy.kept_steps(p), c.kept_steps(p), "cell ({x}, {z})");
        }
    }
    assert!(lazy.kept_steps(center(0, 0)).is_none());
    assert_eq!(lazy.ground_at(center(0, 0)), c.ground_at(center(0, 0)));
}
