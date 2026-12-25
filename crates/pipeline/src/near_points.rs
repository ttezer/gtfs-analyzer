//! Finds the points near a point without comparing every pair.

use rustc_hash::FxHashMap;

const EARTH_RADIUS_M: f64 = 6_371_000.0;

/// Points in cubes of the search radius around the unit sphere. The straight-line distance on the
/// sphere is what `haversine_km` measures for any input, so the poles, the 180° meridian and
/// coordinates out of range need no special case.
pub(crate) struct PointGrid {
    cells: FxHashMap<[i32; 3], Vec<u32>>,
    side: f64,
}

impl PointGrid {
    /// `points`: (number, latitude, longitude). Each cell keeps the order they come in.
    pub(crate) fn new(points: impl Iterator<Item = (u32, f64, f64)>, radius_m: f64) -> Self {
        // Wider than the radius by more than rounding can take away.
        let side = radius_m.max(0.01) / EARTH_RADIUS_M * (1.0 + 1e-6) + 1e-12;
        let mut grid = Self { cells: FxHashMap::default(), side };
        for (number, lat, lon) in points {
            grid.cells.entry(grid.cell(lat, lon)).or_default().push(number);
        }
        grid
    }

    fn cell(&self, lat: f64, lon: f64) -> [i32; 3] {
        let (lat, lon) = ((lat % 360.0).to_radians(), (lon % 360.0).to_radians());
        [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()].map(|v| (v / self.side).floor() as i32)
    }

    pub(crate) fn cells(&self) -> impl Iterator<Item = &[u32]> {
        self.cells.values().map(Vec::as_slice)
    }

    /// The cells that hold every point within the radius, and others.
    pub(crate) fn cells_near(&self, lat: f64, lon: f64) -> impl Iterator<Item = &[u32]> {
        let [x, y, z] = self.cell(lat, lon);
        (0..27).filter_map(move |n| {
            let key = [x + n / 9 - 1, y + n / 3 % 3 - 1, z + n % 3 - 1];
            self.cells.get(&key).map(Vec::as_slice)
        })
    }

    /// Fills `found` with the numbers in `cells_near`, ascending.
    pub(crate) fn near(&self, lat: f64, lon: f64, found: &mut Vec<u32>) {
        found.clear();
        self.cells_near(lat, lon).for_each(|cell| found.extend(cell));
        found.sort_unstable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k5_derived::haversine_km;

    #[test]
    fn every_point_within_the_radius_is_found() {
        let mut seed = 20_261_225u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        // A city, the 180° meridian, the pole, the equator and coordinates out of range.
        let places = [(41.0, 29.0), (52.0, 180.0), (89.99999, 0.0), (0.0, 0.0), (412.0, 29_123_456.0)];
        let mut close = 0;
        for (lat, lon) in places {
            for radius_m in [2.0, 10.0, 150.0] {
                let spread = radius_m / 111_000.0 * 6.0;
                let points: Vec<(f64, f64)> = (0..300)
                    .map(|k| {
                        // Every third point on the other side of the globe's seam.
                        let turn = if k % 3 == 0 { 360.0 } else { 0.0 };
                        (lat + (next() - 0.5) * spread, lon + (next() - 0.5) * spread - turn)
                    })
                    .collect();
                let numbered = points.iter().enumerate().map(|(k, p)| (k as u32, p.0, p.1));
                let grid = PointGrid::new(numbered, radius_m);
                assert_eq!(grid.cells().map(<[u32]>::len).sum::<usize>(), points.len());
                let mut found = Vec::new();
                for &(la, lo) in &points {
                    grid.near(la, lo, &mut found);
                    assert!(found.is_sorted());
                    for (k, p) in points.iter().enumerate() {
                        if haversine_km(la, lo, p.0, p.1) * 1000.0 <= radius_m {
                            close += 1;
                            assert!(found.contains(&(k as u32)), "{la},{lo} {p:?} {radius_m}");
                        }
                    }
                }
            }
        }
        assert!(close > 20_000, "{close}");
    }
}
