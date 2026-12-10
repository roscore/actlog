//! Fixed-seed synthetic log: 6-joint leg, 20 s at 250 Hz, walking + squat, four injected faults.
use std::f32::consts::TAU;
use std::fmt::Write;

struct Rng(u64);

impl Rng {
    fn u(&mut self) -> f32 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Roughly normal noise with standard deviation `s`.
    fn n(&mut self, s: f32) -> f32 {
        (self.u() + self.u() + self.u() - 1.5) * 2.0 * s
    }
}

pub const SAMPLE_JOINTS: [&str; 6] = ["hip_yaw", "hip_roll", "hip_pitch", "knee", "ankle_pitch", "ankle_roll"];

/// Long-layout CSV; positions in rad, time in s.
pub fn sample_csv() -> String {
    const DT: f32 = 0.004;
    // amplitude, offset, squat depth (deg); current base, swing, squat (A)
    const P: [(f32, f32, f32, f32, f32, f32); 6] = [
        (4.0, 0.0, 0.0, 0.3, 1.1, 0.0),
        (3.0, 0.0, 0.0, 0.5, 1.9, 0.0),
        (15.0, 10.0, 40.0, 1.0, 1.5, 2.0),
        (20.0, 30.0, 60.0, 0.0, 0.0, 0.0),
        (10.0, 0.0, -20.0, 0.4, 2.1, 1.0),
        (5.0, 0.0, 0.0, 0.3, 1.6, 0.0),
    ];
    let mut rng = Rng(0x00AC_7106);
    let mut lag = [f32::NAN; 6];
    let mut play = [f32::NAN; 6];
    let mut prev = [f32::NAN; 6];
    let mut out = String::with_capacity(1 << 21);
    out += "# actlog synthetic sample: 6-joint leg, walking + squat, injected faults\n";
    out += "time,joint,pos,vel,cur,temp,cmd_pos\n";
    let rad = |d: f32| d.to_radians();
    for i in 0..5000 {
        let t = i as f32 * DT;
        let squat = if (8.0..11.0).contains(&t) { 0.5 * (1.0 - (TAU * (t - 8.0) / 3.0).cos()) } else { 0.0 };
        for (j, &(a, off, d, cb, ca, cs)) in P.iter().enumerate() {
            let ph = TAU * t + j as f32 * 0.4;
            let cmd = off + a * ph.sin() + d * squat;
            let tau = if j == 3 && (8.0..11.5).contains(&t) { 0.3 } else { 0.01 };
            let stalled = j == 5 && (14.0..15.0).contains(&t);
            if lag[j].is_nan() {
                lag[j] = cmd;
                play[j] = cmd;
            }
            if !stalled {
                lag[j] += (cmd - lag[j]) * (DT / tau).min(1.0);
            }
            let pos = if j == 4 {
                play[j] = play[j].clamp(lag[j] - 0.75, lag[j] + 0.75);
                play[j]
            } else {
                lag[j]
            };
            let vel = if prev[j].is_nan() { 0.0 } else { (pos - prev[j]) / DT };
            prev[j] = pos;
            let cur = match j {
                3 => (3.0 + 0.05 * pos + 0.5 * (cmd - pos) + rng.n(0.03)).clamp(-12.0, 12.0),
                5 if stalled => 5.3 + rng.n(0.03),
                _ => cb + ca * (ph + 0.5).sin() + cs * squat + rng.n(0.03),
            };
            let temp = if j == 2 { 38.0 + 44.0 * (t / 20.0).powf(1.5) } else { 35.0 + j as f32 } + rng.n(0.05);
            let p = pos + rng.n(0.02);
            let v = vel + rng.n(0.1);
            let _ = writeln!(out, "{t:.3},{},{:.5},{:.4},{cur:.3},{temp:.2},{:.5}", SAMPLE_JOINTS[j], rad(p), rad(v), rad(cmd));
        }
    }
    out
}
