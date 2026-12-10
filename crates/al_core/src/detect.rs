//! Rule-based detectors. Signals are in SI-ish units: s, deg, deg/s, A, °C.
use crate::parse::{median_dt, RawLog, Series, TimeUnit};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sev {
    Ok,
    Warn,
    Bad,
}

/// Declaration order is the tie-break when two findings share a severity (later wins).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Data,
    Backlash,
    Track,
    Heat,
    Sat,
    Stall,
}

/// Display order.
pub const KINDS: [Kind; 6] = [Kind::Sat, Kind::Track, Kind::Heat, Kind::Backlash, Kind::Stall, Kind::Data];

#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub kind: Kind,
    pub t0: f32,
    pub t1: f32,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub time_unit: TimeUnit,
    pub pos_deg: bool,
    pub cur_limit: Vec<f32>,
    pub temp_limit: f32,
    pub backlash_tol: f32,
    pub track_thr: f32,
}

/// Default current limit: observed |max| rounded up to a whole ampere.
pub fn default_limit(cur: &[f32]) -> f32 {
    let m = absmax(cur);
    if m > 0.0 { m.ceil() } else { 1.0 }
}

fn absmax(v: &[f32]) -> f32 {
    v.iter().filter(|x| x.is_finite()).fold(0.0, |m, x| m.max(x.abs()))
}

impl Config {
    pub fn auto(log: &RawLog) -> Config {
        let tu = log.time_hint.unwrap_or_else(|| TimeUnit::detect(log.joints.first().map_or(&[][..], |j| &j.t)));
        let maxpos = log.joints.iter().map(|j| absmax(&j.pos).max(absmax(&j.cmd))).fold(0.0, f32::max);
        Config {
            time_unit: tu,
            pos_deg: maxpos > std::f32::consts::TAU,
            cur_limit: log.joints.iter().map(|j| default_limit(&j.cur)).collect(),
            temp_limit: 80.0,
            backlash_tol: 1.0,
            track_thr: 3.0,
        }
    }
}

/// Runs of samples where `cond` holds, kept when they last at least `min` seconds.
/// Returns (runs, number of samples where cond held).
fn runs(t: &[f32], n: usize, cond: impl Fn(usize) -> bool, min: f32) -> (Vec<(f32, f32)>, usize) {
    let dt = median_dt(&t[..n]);
    let (mut out, mut cnt, mut start) = (vec![], 0, None);
    for i in 0..=n {
        if i < n && cond(i) {
            cnt += 1;
            start.get_or_insert(i);
        } else if let Some(s) = start.take() {
            let (a, b) = (t[s], t[i - 1] + dt);
            if b - a >= min - 1e-4 {
                out.push((a, b));
            }
        }
    }
    (out, cnt)
}

fn longest(ev: &[(f32, f32)]) -> f32 {
    ev.iter().fold(0.0, |m, (a, b)| m.max(b - a))
}

#[derive(Clone, Debug)]
pub struct Sat {
    pub limit: f32,
    pub count: usize,
    pub longest: f32,
    pub pct: f32,
    pub ev: Vec<(f32, f32)>,
}

impl Sat {
    pub fn sev(&self) -> Sev {
        if self.ev.is_empty() { Sev::Ok } else if self.pct > 2.0 || self.longest > 0.3 { Sev::Bad } else { Sev::Warn }
    }
}

/// |cur| ≥ 0.97·limit for ≥ 30 ms.
pub fn saturation(t: &[f32], cur: &[f32], limit: f32) -> Option<Sat> {
    let n = t.len().min(cur.len());
    if n == 0 {
        return None;
    }
    let thr = 0.97 * limit;
    let (ev, cnt) = runs(t, n, |i| cur[i].abs() >= thr, 0.030);
    Some(Sat { limit, count: ev.len(), longest: longest(&ev), pct: cnt as f32 * 100.0 / n as f32, ev })
}

#[derive(Clone, Debug)]
pub struct Track {
    pub rms: f32,
    pub max: f32,
    pub thr: f32,
    pub ev: Vec<(f32, f32)>,
}

impl Track {
    pub fn sev(&self) -> Sev {
        if self.ev.is_empty() { Sev::Ok } else if self.max > 2.0 * self.thr { Sev::Bad } else { Sev::Warn }
    }
}

/// e = cmd − pos; event while |e| > thr for ≥ 50 ms.
pub fn tracking(t: &[f32], cmd: &[f32], pos: &[f32], thr: f32) -> Option<Track> {
    let n = t.len().min(cmd.len()).min(pos.len());
    if n == 0 {
        return None;
    }
    let e = |i: usize| cmd[i] - pos[i];
    let (mut ss, mut k, mut max) = (0f64, 0, 0f32);
    for i in 0..n {
        let v = e(i);
        if v.is_finite() {
            ss += (v as f64).powi(2);
            k += 1;
            max = max.max(v.abs());
        }
    }
    let rms = if k > 0 { (ss / k as f64).sqrt() as f32 } else { 0.0 };
    let (ev, _) = runs(t, n, |i| e(i).abs() > thr, 0.050);
    Some(Track { rms, max, thr, ev })
}

#[derive(Clone, Debug)]
pub struct Heat {
    pub limit: f32,
    pub max: f32,
    /// °C/s over the last 20 % of the log.
    pub slope: f32,
    /// Fitted temperature at `t_end`.
    pub at: f32,
    pub t_end: f32,
    pub minutes: Option<f32>,
    pub ev: Vec<(f32, f32)>,
}

impl Heat {
    pub fn sev(&self) -> Sev {
        if self.max >= self.limit {
            Sev::Bad
        } else if self.minutes.is_some_and(|m| m < 10.0) {
            Sev::Warn
        } else {
            Sev::Ok
        }
    }
}

/// temp ≥ limit → Bad; else a linear fit of the last 20 % projects minutes to the limit.
pub fn heat(t: &[f32], temp: &[f32], limit: f32) -> Option<Heat> {
    let n = t.len().min(temp.len());
    let fin: Vec<usize> = (0..n).filter(|&i| temp[i].is_finite() && t[i].is_finite()).collect();
    if fin.is_empty() {
        return None;
    }
    let max = fin.iter().fold(f32::MIN, |m, &i| m.max(temp[i]));
    let tail = &fin[fin.len() - (fin.len() / 5).max(2).min(fin.len())..];
    let k = tail.len() as f64;
    let mt = tail.iter().map(|&i| t[i] as f64).sum::<f64>() / k;
    let my = tail.iter().map(|&i| temp[i] as f64).sum::<f64>() / k;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for &i in tail {
        let dx = t[i] as f64 - mt;
        sxy += dx * (temp[i] as f64 - my);
        sxx += dx * dx;
    }
    let slope = if sxx > 0.0 { (sxy / sxx) as f32 } else { 0.0 };
    let t_end = t[*fin.last().unwrap_or(&0)];
    let at = (my + slope as f64 * (t_end as f64 - mt)) as f32;
    // ponytail: 1e-4 °C/s noise floor; below it the log is treated as flat.
    let minutes = (max < limit && slope > 1e-4).then(|| ((limit - at) / slope / 60.0).max(0.0)).filter(|m| m.is_finite());
    let ev = fin.iter().find(|&&i| temp[i] >= limit).map(|&i| vec![(t[i], t_end)]).unwrap_or_default();
    Some(Heat { limit, max, slope, at, t_end, minutes, ev })
}

#[derive(Clone, Debug)]
pub struct Backlash {
    pub db: f32,
    pub n: usize,
    pub tol: f32,
}

impl Backlash {
    pub fn sev(&self) -> Sev {
        if self.db > 2.0 * self.tol { Sev::Bad } else if self.db > self.tol { Sev::Warn } else { Sev::Ok }
    }
}

/// At each command reversal: command travel minus position travel at the moment the position
/// has moved 0.1° the new way. Median over reversals (needs ≥ 3).
pub fn backlash(cmd: &[f32], pos: &[f32]) -> Option<Backlash> {
    const H: f32 = 0.5; // reversal hysteresis, deg
    const D: f32 = 0.1; // "position started moving", deg
    let n = cmd.len().min(pos.len());
    let fin: Vec<usize> = (0..n).filter(|&i| cmd[i].is_finite()).collect();
    let &first = fin.first()?;
    let (mut dir, mut ext, mut revs) = (0f32, first, vec![]);
    for &i in &fin {
        let c = cmd[i];
        if dir == 0.0 {
            if (c - cmd[ext]).abs() > H {
                dir = (c - cmd[ext]).signum();
                ext = i;
            }
        } else if dir * (c - cmd[ext]) > 0.0 {
            ext = i;
        } else if dir * (cmd[ext] - c) > H {
            dir = -dir;
            revs.push((ext, dir));
            ext = i;
        }
    }
    let mut vals = vec![];
    for (k, &(r, s)) in revs.iter().enumerate() {
        let end = revs.get(k + 1).map_or(n, |x| x.0);
        let mut pe = f32::NAN;
        for i in r..end {
            let p = pos[i];
            if !p.is_finite() {
                continue;
            }
            if !pe.is_finite() || s * (p - pe) < 0.0 {
                pe = p;
            } else if s * (p - pe) > D {
                let v = s * (cmd[i] - cmd[r]) - s * (p - pe);
                if v.is_finite() {
                    vals.push(v.max(0.0));
                }
                break;
            }
        }
    }
    if vals.len() < 3 {
        return None;
    }
    let m = vals.len() / 2;
    let db = *vals.select_nth_unstable_by(m, |a, b| a.total_cmp(b)).1;
    Some(Backlash { db, n: vals.len(), tol: 1.0 })
}

#[derive(Clone, Debug)]
pub struct Stall {
    pub count: usize,
    pub longest: f32,
    pub ev: Vec<(f32, f32)>,
}

impl Stall {
    pub fn sev(&self) -> Sev {
        if self.ev.is_empty() { Sev::Ok } else { Sev::Bad }
    }
}

/// |cur| > 0.6·limit, |vel| < 1 deg/s while |d cmd/dt| > 5 deg/s or |e| > thr, for ≥ 200 ms.
pub fn stall(t: &[f32], cur: &[f32], vel: &[f32], cmd: &[f32], pos: &[f32], limit: f32, thr: f32) -> Option<Stall> {
    let n = t.len().min(cur.len()).min(vel.len()).min(cmd.len());
    if n == 0 {
        return None;
    }
    let cv = |i: usize| {
        let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
        let dt = t[b] - t[a];
        if dt > 0.0 { (cmd[b] - cmd[a]) / dt } else { 0.0 }
    };
    let e = |i: usize| pos.get(i).map_or(0.0, |p| cmd[i] - p);
    let (ev, _) = runs(t, n, |i| cur[i].abs() > 0.6 * limit && vel[i].abs() < 1.0 && (cv(i).abs() > 5.0 || e(i).abs() > thr), 0.2);
    Some(Stall { count: ev.len(), longest: longest(&ev), ev })
}

#[derive(Clone, Debug, Default)]
pub struct Quality {
    pub n: usize,
    pub dt: f32,
    pub gaps: usize,
    pub nonmono: usize,
    pub dropped: usize,
    pub nan: usize,
    pub ev: Vec<(f32, f32)>,
}

impl Quality {
    pub fn sev(&self) -> Sev {
        if self.nonmono > 0 || self.dropped * 100 > self.n || self.nan * 100 > self.n { Sev::Warn } else { Sev::Ok }
    }
}

/// Gaps (> 3× median step), non-monotonic steps, dropped-sample estimate, NaN cells.
pub fn quality(s: &Series) -> Quality {
    let dt = median_dt(&s.t);
    let mut q = Quality { n: s.t.len(), dt, ..Default::default() };
    for w in s.t.windows(2) {
        let d = w[1] - w[0];
        if !(d > 0.0) {
            q.nonmono += 1;
        } else if dt > 0.0 && d > 3.0 * dt {
            q.gaps += 1;
            q.dropped += ((d / dt).round() as usize).saturating_sub(1);
            q.ev.push((w[0], w[1]));
        }
    }
    q.nan = [&s.pos, &s.vel, &s.cur, &s.temp, &s.cmd].iter().map(|c| c.iter().filter(|v| !v.is_finite()).count()).sum();
    q
}

#[derive(Clone, Debug)]
pub struct JointReport {
    pub name: String,
    pub sat: Option<Sat>,
    pub track: Option<Track>,
    pub heat: Option<Heat>,
    pub backlash: Option<Backlash>,
    pub stall: Option<Stall>,
    pub q: Quality,
    pub sev: Sev,
    pub worst: Option<Kind>,
    pub events: Vec<Event>,
}

impl JointReport {
    /// None = the detector had no data.
    pub fn sev_of(&self, k: Kind) -> Option<Sev> {
        match k {
            Kind::Sat => self.sat.as_ref().map(Sat::sev),
            Kind::Track => self.track.as_ref().map(Track::sev),
            Kind::Heat => self.heat.as_ref().map(Heat::sev),
            Kind::Backlash => self.backlash.as_ref().map(Backlash::sev),
            Kind::Stall => self.stall.as_ref().map(Stall::sev),
            Kind::Data => Some(self.q.sev()),
        }
    }
    pub fn count_of(&self, k: Kind) -> usize {
        self.events.iter().filter(|e| e.kind == k).count()
    }
}

pub struct Analysis {
    /// Converted series: s, deg, deg/s, A, °C.
    pub joints: Vec<Series>,
    pub reports: Vec<JointReport>,
    pub overall: Sev,
    /// Joint index of the single worst finding.
    pub worst: Option<usize>,
    pub duration: f32,
}

/// Convert file units to s / deg.
pub fn prepare(log: &RawLog, cfg: &Config) -> Vec<Series> {
    let ts = cfg.time_unit.scale();
    let ps = if cfg.pos_deg { 1.0 } else { 180.0 / std::f32::consts::PI };
    let sc = |v: &[f32], k: f32| v.iter().map(|x| x * k).collect();
    log.joints
        .iter()
        .map(|j| Series {
            name: j.name.clone(),
            t: sc(&j.t, ts),
            pos: sc(&j.pos, ps),
            vel: sc(&j.vel, ps),
            cur: j.cur.clone(),
            temp: j.temp.clone(),
            cmd: sc(&j.cmd, ps),
        })
        .collect()
}

pub fn analyze_joint(s: &Series, limit: f32, cfg: &Config) -> JointReport {
    let mut r = JointReport {
        name: s.name.clone(),
        sat: saturation(&s.t, &s.cur, limit),
        track: tracking(&s.t, &s.cmd, &s.pos, cfg.track_thr),
        heat: heat(&s.t, &s.temp, cfg.temp_limit),
        backlash: backlash(&s.cmd, &s.pos).map(|b| Backlash { tol: cfg.backlash_tol, ..b }),
        stall: stall(&s.t, &s.cur, &s.vel, &s.cmd, &s.pos, limit, cfg.track_thr),
        q: quality(s),
        sev: Sev::Ok,
        worst: None,
        events: vec![],
    };
    let mut ev = vec![];
    let mut add = |kind, v: Option<&Vec<(f32, f32)>>| ev.extend(v.into_iter().flatten().map(|&(t0, t1)| Event { kind, t0, t1 }));
    add(Kind::Sat, r.sat.as_ref().map(|x| &x.ev));
    add(Kind::Track, r.track.as_ref().map(|x| &x.ev));
    add(Kind::Heat, r.heat.as_ref().map(|x| &x.ev));
    add(Kind::Stall, r.stall.as_ref().map(|x| &x.ev));
    add(Kind::Data, Some(&r.q.ev));
    ev.sort_by(|a, b| a.t0.total_cmp(&b.t0));
    r.events = ev;
    let best = KINDS.iter().filter_map(|&k| r.sev_of(k).map(|s| (s, k))).max();
    if let Some((s, k)) = best {
        r.sev = s;
        r.worst = (s > Sev::Ok).then_some(k);
    }
    r
}

pub fn analyze(log: &RawLog, cfg: &Config) -> Analysis {
    let joints = prepare(log, cfg);
    let reports: Vec<JointReport> =
        joints.iter().enumerate().map(|(i, s)| analyze_joint(s, cfg.cur_limit.get(i).copied().unwrap_or(1.0), cfg)).collect();
    let worst = (0..reports.len()).filter(|&i| reports[i].worst.is_some()).max_by_key(|&i| (reports[i].sev, reports[i].worst));
    let overall = reports.iter().map(|r| r.sev).max().unwrap_or(Sev::Ok);
    let duration = joints.iter().flat_map(|j| j.t.iter()).filter(|t| t.is_finite()).fold(0.0, |m: f32, &t| m.max(t));
    Analysis { joints, reports, overall, worst, duration }
}

/// Min/max per pixel column over [t0, t1]; NaN for empty columns. Assumes t mostly sorted.
pub fn decimate(t: &[f32], y: &[f32], t0: f32, t1: f32, cols: usize) -> Vec<[f32; 2]> {
    let n = t.len().min(y.len());
    let mut out = vec![[f32::NAN; 2]; cols];
    if cols == 0 || n == 0 || !(t1 > t0) {
        return out;
    }
    let k = cols as f32 / (t1 - t0);
    for i in t[..n].partition_point(|&x| x < t0)..n {
        if t[i] > t1 {
            break;
        }
        let v = y[i];
        if !v.is_finite() {
            continue;
        }
        let o = &mut out[(((t[i] - t0) * k) as usize).min(cols - 1)];
        if !(v >= o[0]) {
            o[0] = v;
        }
        if !(v <= o[1]) {
            o[1] = v;
        }
    }
    out
}
