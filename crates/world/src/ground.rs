//! Footprint helpers: polygons from the place's plain arrays.

use alloc::vec::Vec;

use crate::math::V2;

pub fn to_v2(poly: &[[f32; 2]]) -> Vec<V2> {
    poly.iter().map(|&p| V2::from_array(p)).collect()
}

pub fn centroid(poly: &[V2]) -> V2 {
    let mut c = V2::new(0.0, 0.0);
    for &p in poly {
        c = c + p;
    }
    c * (1.0 / poly.len() as f32)
}
