//! 3x3 matrices and the game's angles (4096 a full turn), through the pinned `libm`: the same bits on every platform.
#![allow(clippy::indexing_slicing)] // rows and columns 0..3 of fixed arrays
use std::f64::consts::PI;

pub type V3 = [f64; 3];
pub type M3 = [[f64; 3]; 3];

pub fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
pub fn apply(a: &M3, v: V3) -> V3 {
    std::array::from_fn(|i| (0..3).map(|k| a[i][k] * v[k]).sum())
}
/// Sine and cosine of a game angle.
pub fn sin_cos(a: i32) -> (f64, f64) {
    libm::sincos(f64::from(a) * PI / 2048.)
}
/// The game's order (0x800427d8): Rx * Ry * Rz.
pub fn euler(r: [i32; 3]) -> M3 {
    let [(sx, cx), (sy, cy), (sz, cz)] = r.map(sin_cos);
    let x = [[1., 0., 0.], [0., cx, -sx], [0., sx, cx]];
    let y = [[cy, 0., sy], [0., 1., 0.], [-sy, 0., cy]];
    let z = [[cz, -sz, 0.], [sz, cz, 0.], [0., 0., 1.]];
    mul(&mul(&x, &y), &z)
}

/// Metres per game unit: fighters come out around human height.
pub const SCALE: f64 = 1. / 1000.;

/// The game is y down and its fighters face -z; glTF is y up, facing z: half a turn about x.
pub fn position(v: V3) -> V3 {
    [v[0] * SCALE, -v[1] * SCALE, -v[2] * SCALE]
}
/// A rotation with its axes turned as in [`position`].
pub fn turned(m: &M3) -> M3 {
    let s = [1., -1., -1.];
    std::array::from_fn(|i| std::array::from_fn(|j| m[i][j] * s[i] * s[j]))
}
/// The rotation that undoes one.
pub fn back(m: &M3) -> M3 {
    std::array::from_fn(|i| m.map(|r| r[i]))
}
/// A rotation as a glTF quaternion, axes turned as in [`position`].
pub fn quaternion(m: &M3) -> [f64; 4] {
    let m = turned(m);
    let t = m[0][0] + m[1][1] + m[2][2];
    let q = if t > 0. {
        let s = (t + 1.).sqrt() * 2.;
        [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, s / 4.]
    } else {
        let i = (0..3).max_by(|&a, &b| m[a][a].total_cmp(&m[b][b])).unwrap_or(0);
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let s = (1. + m[i][i] - m[j][j] - m[k][k]).max(0.).sqrt() * 2.;
        let mut q = [0.; 4];
        q[i] = s / 4.;
        q[j] = (m[j][i] + m[i][j]) / s;
        q[k] = (m[k][i] + m[i][k]) / s;
        q[3] = (m[k][j] - m[j][k]) / s;
        q
    };
    let l = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    q.map(|x| x / l)
}

#[test]
fn euler_order() {
    // a quarter turn about z, then one about x
    let v = apply(&euler([1024, 0, 1024]), [1., 0., 0.]);
    assert!(v.iter().zip([0., 0., 1.]).all(|(a, b)| (a - b).abs() < 1e-9), "{v:?}");
}
