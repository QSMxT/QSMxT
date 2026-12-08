//! How a scan's magnitude images sit relative to its phase images, from their headers.
//!
//! A run is processed on the first phase echo's grid, and every image is indexed on it. Some
//! exports store the magnitude in another voxel order than the phase (Bruker reconstructions of
//! one scan, for one), with affines that place every voxel at the same point in space: the same
//! grid, its axes listed in another order or run the other way. Reordering the magnitude's voxels
//! puts it on the phase's grid exactly, with no interpolation ([`Reorientation`]). A magnitude on
//! another grid altogether (another matrix, voxel size or position) cannot be used with the phase
//! voxel for voxel: the run goes ahead on the phase alone ([`MagnitudeGrid::Different`]).
//!
//! The affines are those `qsm_core::io` reads (the sform, else the qform), the same each step of
//! the run places its images with.

use serde::{Deserialize, Serialize};

/// An image's matrix size and voxel-to-world affine (row-major 4×4, mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub dims: (usize, usize, usize),
    pub affine: [f64; 16],
}

/// The reordering that takes the magnitude's voxels onto the phase's grid: phase axis `i` is the
/// magnitude's axis `perm[i]`, reversed when `flip[i]` ([`qsm_core::geometry::reorient`]'s
/// convention).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reorientation {
    pub perm: [usize; 3],
    pub flip: [bool; 3],
}

impl Reorientation {
    /// `data`, a magnitude of matrix size `dims`, on the phase's grid, and its new matrix size.
    /// A gather: every value is kept as it is.
    pub fn apply(&self, data: &[f64], dims: (usize, usize, usize)) -> (Vec<f64>, (usize, usize, usize)) {
        qsm_core::geometry::reorient(data, dims, self.perm, self.flip)
    }

    /// The matrix size a magnitude of matrix size `dims` has once reordered.
    pub fn dims(&self, dims: (usize, usize, usize)) -> (usize, usize, usize) {
        let d = [dims.0, dims.1, dims.2];
        (d[self.perm[0]], d[self.perm[1]], d[self.perm[2]])
    }

    /// The phase's axes in words, for the log: "the magnitude's axes 1, 3, 2, the third reversed".
    pub fn describe(&self) -> String {
        let order: Vec<String> = self.perm.iter().map(|a| (a + 1).to_string()).collect();
        let ordinals = ["first", "second", "third"];
        let reversed: Vec<&str> = (0..3).filter(|&i| self.flip[i]).map(|i| ordinals[i]).collect();
        let reversed = match reversed.as_slice() {
            [] => String::new(),
            [one] => format!(", the {one} reversed"),
            [a, b] => format!(", the {a} and {b} reversed"),
            _ => ", all three reversed".to_string(),
        };
        format!("the magnitude's axes {}{reversed}", order.join(", "))
    }
}

/// How the magnitude's grid relates to the phase's ([`magnitude_grid`]).
#[derive(Debug, Clone, PartialEq)]
pub enum MagnitudeGrid {
    /// Used as it is: the same grid, or the same matrix size (whose voxels are taken to match, as
    /// they always have been).
    Same,
    /// The same grid with its axes in another order or direction: reordered onto the phase's.
    Reoriented(Reorientation),
    /// Another grid: what differs, in words ("the magnitude is 192x80x256 voxels of …").
    Different(String),
}

/// The voxel size along each axis of `affine`: its columns' lengths.
fn voxel_sizes(affine: &[f64; 16]) -> [f64; 3] {
    std::array::from_fn(|j| (0..3).map(|r| affine[4 * r + j].powi(2)).sum::<f64>().sqrt())
}

fn column(affine: &[f64; 16], j: usize) -> [f64; 3] {
    [affine[j], affine[4 + j], affine[8 + j]]
}

/// The largest difference between `a` and `sign`·`b`.
fn distance(a: [f64; 3], b: [f64; 3], sign: f64) -> f64 {
    (0..3).map(|k| (a[k] - sign * b[k]).abs()).fold(0.0, f64::max)
}

/// How `magnitude`'s grid relates to `phase`'s.
///
/// The magnitude is reordered when some order and direction of its axes gives the phase's matrix
/// size and puts every voxel within a hundredth of a voxel of the phase's; that is checked on the
/// axis steps and the first voxel's position, which fix every other voxel's. Without such an
/// order, a magnitude of the phase's matrix size is used as it is; any other is on another grid.
pub fn magnitude_grid(phase: Grid, magnitude: Grid) -> MagnitudeGrid {
    if crate::stages::r2::same_grid(phase.dims, &phase.affine, magnitude.dims, &magnitude.affine) {
        return MagnitudeGrid::Same;
    }
    match reorientation(phase, magnitude) {
        Some(r) if r.perm == [0, 1, 2] && r.flip == [false; 3] => MagnitudeGrid::Same,
        Some(r) => MagnitudeGrid::Reoriented(r),
        None if phase.dims == magnitude.dims => MagnitudeGrid::Same,
        None => MagnitudeGrid::Different(describe_difference(phase, magnitude)),
    }
}

/// The order and direction of `magnitude`'s axes that put its voxels on `phase`'s, if any.
fn reorientation(phase: Grid, magnitude: Grid) -> Option<Reorientation> {
    let smallest = voxel_sizes(&phase.affine).into_iter().fold(f64::INFINITY, f64::min);
    let tolerance = (smallest * 1e-2).max(1e-4);
    let mag_dims = [magnitude.dims.0, magnitude.dims.1, magnitude.dims.2];
    let mut perm = [usize::MAX; 3];
    let mut flip = [false; 3];
    for i in 0..3 {
        let c = column(&phase.affine, i);
        let (j, reversed) = (0..3).filter(|j| !perm.contains(j)).find_map(|j| {
            let d = column(&magnitude.affine, j);
            if distance(c, d, 1.0) < tolerance {
                Some((j, false))
            } else if distance(c, d, -1.0) < tolerance {
                Some((j, true))
            } else {
                None
            }
        })?;
        perm[i] = j;
        flip[i] = reversed;
    }
    let r = Reorientation { perm, flip };
    if r.dims(magnitude.dims) != phase.dims {
        return None;
    }
    // The reordered magnitude's first voxel: the far end of each reversed axis.
    let mut origin = [magnitude.affine[3], magnitude.affine[7], magnitude.affine[11]];
    for i in (0..3).filter(|&i| flip[i]) {
        let step = column(&magnitude.affine, perm[i]);
        let n = (mag_dims[perm[i]] - 1) as f64;
        for k in 0..3 {
            origin[k] += n * step[k];
        }
    }
    let phase_origin = [phase.affine[3], phase.affine[7], phase.affine[11]];
    (distance(origin, phase_origin, 1.0) < tolerance).then_some(r)
}

/// "the magnitude is 192x80x256 voxels of 0.10x0.10x0.10 mm, the phase 192x256x80 voxels of
/// 0.10x0.10x0.10 mm, and no order of the magnitude's axes puts its voxels on the phase's".
fn describe_difference(phase: Grid, magnitude: Grid) -> String {
    let grid = |g: Grid| {
        let v = voxel_sizes(&g.affine);
        format!("{}x{}x{} voxels of {:.2}x{:.2}x{:.2} mm", g.dims.0, g.dims.1, g.dims.2, v[0], v[1], v[2])
    };
    format!("the magnitude is {}, the phase {}, and no order of the magnitude's axes puts its voxels \
             on the phase's", grid(magnitude), grid(phase))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of `dims` with voxel axes along `columns` (each a world-space step, mm) from `origin`.
    fn grid(dims: (usize, usize, usize), columns: [[f64; 3]; 3], origin: [f64; 3]) -> Grid {
        let mut affine = [0.0; 16];
        for (j, c) in columns.iter().enumerate() {
            for k in 0..3 {
                affine[4 * k + j] = c[k];
            }
        }
        affine[3] = origin[0];
        affine[7] = origin[1];
        affine[11] = origin[2];
        affine[15] = 1.0;
        Grid { dims, affine }
    }

    /// A Bruker-like phase grid: 192x256x80, 0.1 x 0.1 x 0.2 mm, slightly tilted.
    fn phase() -> Grid {
        let (c, s) = (10f64.to_radians().cos(), 10f64.to_radians().sin());
        grid((192, 256, 80), [[0.1, 0.0, 0.0], [0.0, 0.1 * c, 0.1 * s], [0.0, -0.2 * s, 0.2 * c]], [-9.6, -12.0, 4.0])
    }

    /// `g`'s voxels listed with `r` undone: a grid that `r` takes back onto `g`.
    fn stored_as(g: Grid, r: Reorientation) -> Grid {
        let (inv_perm, inv_flip) = qsm_core::geometry::invert_alignment(r.perm, r.flip);
        let dims = Reorientation { perm: inv_perm, flip: inv_flip }.dims(g.dims);
        let d = [g.dims.0, g.dims.1, g.dims.2];
        let mut columns = [[0.0; 3]; 3];
        let mut origin = column(&g.affine, 3);
        // Magnitude axis j is phase axis inv_perm[j], reversed when the phase's is.
        for (j, c) in columns.iter_mut().enumerate() {
            let i = inv_perm[j];
            let step = column(&g.affine, i);
            let sign = if r.flip[i] { -1.0 } else { 1.0 };
            *c = step.map(|x| sign * x);
            if r.flip[i] {
                for k in 0..3 {
                    origin[k] += (d[i] - 1) as f64 * step[k];
                }
            }
        }
        grid(dims, columns, origin)
    }

    #[test]
    fn the_same_grid_is_used_as_it_is() {
        assert_eq!(magnitude_grid(phase(), phase()), MagnitudeGrid::Same);
    }

    #[test]
    fn a_magnitude_stored_in_another_axis_order_is_reordered_onto_the_phase() {
        let swap = Reorientation { perm: [0, 2, 1], flip: [false; 3] };
        let mag = stored_as(phase(), swap);
        assert_eq!(mag.dims, (192, 80, 256));
        assert_eq!(magnitude_grid(phase(), mag), MagnitudeGrid::Reoriented(swap));
        for r in [
            Reorientation { perm: [2, 0, 1], flip: [true, false, true] },
            Reorientation { perm: [0, 1, 2], flip: [false, true, false] },
            Reorientation { perm: [1, 2, 0], flip: [true, true, true] },
        ] {
            assert_eq!(magnitude_grid(phase(), stored_as(phase(), r)), MagnitudeGrid::Reoriented(r), "{r:?}");
        }
    }

    #[test]
    fn reordering_moves_every_voxel_to_its_place_on_the_phase_grid() {
        let small = grid((3, 4, 2), [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 2.0]], [0.0; 3]);
        let r = Reorientation { perm: [2, 0, 1], flip: [true, false, true] };
        let mag = stored_as(small, r);
        // Each magnitude voxel holds the index of the phase voxel at its position in space.
        let world = |g: Grid, (x, y, z): (usize, usize, usize)| -> [i64; 3] {
            std::array::from_fn(|k| (g.affine[4 * k] * x as f64 + g.affine[4 * k + 1] * y as f64
                + g.affine[4 * k + 2] * z as f64 + g.affine[4 * k + 3]).round() as i64)
        };
        let index_at = |w: [i64; 3]| -> f64 {
            let (x, y, z) = (w[0] as usize, w[1] as usize, (w[2] / 2) as usize);
            (x + 3 * (y + 4 * z)) as f64
        };
        let (mx, my, mz) = mag.dims;
        let data: Vec<f64> = (0..mz).flat_map(|z| (0..my).flat_map(move |y| (0..mx).map(move |x| (x, y, z))))
            .map(|v| index_at(world(mag, v))).collect();
        let MagnitudeGrid::Reoriented(found) = magnitude_grid(small, mag) else { panic!("not reordered") };
        let (out, dims) = found.apply(&data, mag.dims);
        assert_eq!(dims, small.dims);
        assert_eq!(out, (0..24).map(f64::from).collect::<Vec<_>>());
    }

    #[test]
    fn a_magnitude_on_another_grid_is_named_as_different() {
        let p = phase();
        // Another matrix (cropped), another voxel size, and the right axes in the wrong place.
        let cropped = Grid { dims: (192, 256, 64), ..p };
        let mut coarse = p;
        for k in 0..3 {
            coarse.affine[4 * k] *= 2.0;
        }
        coarse.dims = (96, 256, 80);
        let mut shifted = stored_as(p, Reorientation { perm: [0, 2, 1], flip: [false; 3] });
        shifted.affine[3] += 0.5;
        for mag in [cropped, coarse, shifted] {
            let MagnitudeGrid::Different(why) = magnitude_grid(p, mag) else { panic!("{mag:?} was not different") };
            assert!(why.starts_with(&format!("the magnitude is {}x{}x{} voxels", mag.dims.0, mag.dims.1, mag.dims.2)), "{why}");
        }
    }

    #[test]
    fn a_magnitude_of_the_phase_matrix_size_is_used_as_it_is_whatever_its_affine() {
        let mut moved = phase();
        moved.affine[3] += 5.0;
        assert_eq!(magnitude_grid(phase(), moved), MagnitudeGrid::Same);
    }

    #[test]
    fn header_rounding_is_not_a_reordering() {
        let mut rounded = phase();
        rounded.affine[3] += 2e-4;
        assert_eq!(magnitude_grid(phase(), rounded), MagnitudeGrid::Same);
    }

    #[test]
    fn the_reordering_is_described_by_axis() {
        assert_eq!(Reorientation { perm: [0, 2, 1], flip: [false; 3] }.describe(), "the magnitude's axes 1, 3, 2");
        assert_eq!(Reorientation { perm: [2, 0, 1], flip: [true, false, true] }.describe(),
                   "the magnitude's axes 3, 1, 2, the first and third reversed");
    }
}
