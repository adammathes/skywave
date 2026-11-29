//! Signs: the pictograms shop signs, billboards and ad boxes carry ([`pictogram`]), and
//! what a shop's sign shows ([`ShopSign`]). Signs carry no lettering: pictures, colors and
//! light only.
//!
//! Everything is a pure function of its seed.

pub mod pictogram;

use crate::grammar::SignRules;
use crate::math::V2;
use pictogram::Pictogram;

/// One shop's sign: the picture of its trade, if it has one, and how it is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShopSign {
    pub pictogram: Option<Pictogram>,
    /// A backlit panel rather than a dark box framed in neon.
    pub lit_box: bool,
}

impl ShopSign {
    /// Draws the sign of a shop from the hash `h`: a trade of `rules` by weight, then one
    /// of its pictograms.
    pub fn draw(rules: &SignRules, h: u64) -> ShopSign {
        let pictogram = pick(&rules.trades, |t| t.weight, h)
            .and_then(|t| pick(&t.pictograms, |p| p.1, h >> 16))
            .map(|p| p.0);
        ShopSign {
            pictogram,
            lit_box: ((h >> 40) & 255) < u64::from(rules.lit_box_256),
        }
    }
}

/// The item `r` (any number; reduced modulo the total weight) picks from weighted `items`;
/// `None` when there are none.
fn pick<T>(items: &[T], weight: impl Fn(&T) -> u32, r: u64) -> Option<&T> {
    let total: u64 = items.iter().map(|t| u64::from(weight(t))).sum();
    let mut r = r % total.max(1);
    for t in items {
        let w = u64::from(weight(t));
        if r < w {
            return Some(t);
        }
        r -= w;
    }
    items.last()
}

/// The key of the street edge `edge` lies on (what a street-name post's `text_seed` is
/// built from): the same for every edge along one straight line (its chord's heading in 4
/// degree steps and its offset from the origin in 24 m steps, so both carriageways of a
/// boulevard share it), with bit 15 set on arterials.
pub fn street_key(place: &place::Place, edge: usize) -> u16 {
    let e = &place.roads.edges[edge];
    let (a, b) = (
        place.roads.nodes[e.a as usize].pos,
        place.roads.nodes[e.b as usize].pos,
    );
    let mut d = V2::new(b[0] - a[0], b[1] - a[1]);
    let len = d.length();
    if len < 1e-3 {
        return 0;
    }
    d = d * (1.0 / len);
    // Headings from -45 to 135 degrees, so a grid's two axes sit mid-range.
    let mut deg = crate::math::atan2(d.y, d.x).to_degrees();
    if deg < -45.0 {
        deg += 180.0;
    } else if deg >= 135.0 {
        deg -= 180.0;
    }
    let (sin, cos) = crate::math::sin_cos(deg.to_radians());
    let n = V2::new(-sin, cos);
    let off = n.x * a[0] + n.y * a[1];
    let h = skywave_core::mix64(
        (crate::math::floor(deg / 4.0 + 0.5) as i64 as u64) << 32
            ^ (crate::math::floor(off / 24.0 + 0.5) as i64 as u64),
    );
    let arterial = matches!(
        e.class,
        place::RoadClass::Arterial | place::RoadClass::Beachfront
    );
    (h as u16 & 0x7FFF) | u16::from(arterial) << 15
}
