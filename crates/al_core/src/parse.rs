//! CSV sniffing, header mapping (long / wide layouts) and columnar parsing.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    S,
    Ms,
    Us,
}

impl TimeUnit {
    pub fn scale(self) -> f32 {
        match self {
            TimeUnit::S => 1.0,
            TimeUnit::Ms => 1e-3,
            TimeUnit::Us => 1e-6,
        }
    }
    /// Guess from the median sample interval: < 0.5 → s, < 500 → ms, else µs.
    pub fn detect(t: &[f32]) -> TimeUnit {
        let dt = median_dt(t);
        if dt < 0.5 {
            TimeUnit::S
        } else if dt < 500.0 {
            TimeUnit::Ms
        } else {
            TimeUnit::Us
        }
    }
}

/// Median of the positive, finite time steps (0 when there are none).
pub fn median_dt(t: &[f32]) -> f32 {
    let mut d: Vec<f32> = t.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0.0 && d.is_finite()).collect();
    if d.is_empty() {
        return 0.0;
    }
    let m = d.len() / 2;
    *d.select_nth_unstable_by(m, |a, b| a.total_cmp(b)).1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Long,
    Wide,
}

/// Column indices of the per-joint signals; None = not in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cols {
    pub pos: Option<usize>,
    pub vel: Option<usize>,
    pub cur: Option<usize>,
    pub temp: Option<usize>,
    pub cmd: Option<usize>,
}

impl Cols {
    pub fn get(&self, role: usize) -> Option<usize> {
        [self.pos, self.vel, self.cur, self.temp, self.cmd][role]
    }
    pub fn set(&mut self, role: usize, v: Option<usize>) {
        *[&mut self.pos, &mut self.vel, &mut self.cur, &mut self.temp, &mut self.cmd][role] = v;
    }
}

/// Long layout: `joint` is the name column and `joints` holds one unnamed entry.
/// Wide layout: one entry per joint prefix.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub layout: Layout,
    pub time: usize,
    pub joint: Option<usize>,
    pub joints: Vec<(String, Cols)>,
}

#[derive(Clone, Debug, Default)]
pub struct Series {
    pub name: String,
    pub t: Vec<f32>,
    pub pos: Vec<f32>,
    pub vel: Vec<f32>,
    pub cur: Vec<f32>,
    pub temp: Vec<f32>,
    pub cmd: Vec<f32>,
}

impl Series {
    fn col(&mut self, role: usize) -> &mut Vec<f32> {
        [&mut self.pos, &mut self.vel, &mut self.cur, &mut self.temp, &mut self.cmd][role]
    }
}

#[derive(Clone, Debug)]
pub struct RawLog {
    pub header: Vec<String>,
    pub mapping: Mapping,
    pub time_hint: Option<TimeUnit>,
    /// Times are relative to the first row, still in file units.
    pub joints: Vec<Series>,
    pub rows: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ErrKind {
    Empty,
    NoTime,
    NoColumns,
    NoJoint,
    NoRows,
    NotNumber(String),
    MissingCell(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub kind: ErrKind,
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Sig(usize),
    Skip,
}

// Longest first so suffix matching prefers "cmd_pos" over "pos".
const SYN: &[(&str, Role)] = &[
    ("torque_current", Role::Sig(2)),
    ("winding_temp", Role::Sig(3)),
    ("temperature", Role::Sig(3)),
    ("cmd_current", Role::Skip),
    ("position", Role::Sig(0)),
    ("velocity", Role::Sig(1)),
    ("cmd_cur", Role::Skip),
    ("current", Role::Sig(2)),
    ("cmd_pos", Role::Sig(4)),
    ("pos_cmd", Role::Sig(4)),
    ("target", Role::Sig(4)),
    ("q_des", Role::Sig(4)),
    ("speed", Role::Sig(1)),
    ("angle", Role::Sig(0)),
    ("temp", Role::Sig(3)),
    ("cmd", Role::Sig(4)),
    ("ref", Role::Sig(4)),
    ("pos", Role::Sig(0)),
    ("vel", Role::Sig(1)),
    ("cur", Role::Sig(2)),
    ("dq", Role::Sig(1)),
    ("iq", Role::Sig(2)),
    ("q", Role::Sig(0)),
    ("i", Role::Sig(2)),
];

fn norm(h: &str) -> String {
    h.trim().trim_matches('"').to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

fn time_unit_of(h: &str) -> Option<Option<TimeUnit>> {
    for base in ["timestamp", "time", "t"] {
        if let Some(rest) = h.strip_prefix(base) {
            return match rest {
                "" => Some(None),
                "_s" => Some(Some(TimeUnit::S)),
                "_ms" => Some(Some(TimeUnit::Ms)),
                "_us" => Some(Some(TimeUnit::Us)),
                _ => continue,
            };
        }
    }
    None
}

fn is_joint(h: &str) -> bool {
    matches!(h, "joint" | "joint_name" | "name" | "motor" | "actuator" | "id")
}

fn exact(h: &str) -> Option<Role> {
    SYN.iter().find(|(s, _)| *s == h).map(|&(_, r)| r)
}

/// Delimiter with the most hits in the header line.
pub fn detect_delim(header: &str) -> char {
    [',', ';', '\t'].into_iter().max_by_key(|&d| (header.matches(d).count(), d == ',')).unwrap_or(',')
}

fn data_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end_matches('\r'))).filter(|(_, l)| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with('#')
    })
}

/// Header cells and a best-guess mapping.
pub fn guess(text: &str) -> Result<(Vec<String>, Mapping, Option<TimeUnit>), ParseError> {
    let (line, head) = data_lines(text).next().ok_or(ParseError { line: 1, kind: ErrKind::Empty })?;
    let header: Vec<String> = head.split(detect_delim(head)).map(|h| h.trim().trim_matches('"').to_string()).collect();
    let n: Vec<String> = header.iter().map(|h| norm(h)).collect();
    let err = |kind| ParseError { line, kind };
    let (time, hint) = n.iter().enumerate().find_map(|(i, h)| time_unit_of(h).map(|u| (i, u))).ok_or(err(ErrKind::NoTime))?;
    let mut flat = Cols::default();
    for (i, h) in n.iter().enumerate() {
        if let Some(Role::Sig(r)) = exact(h) {
            if flat.get(r).is_none() {
                flat.set(r, Some(i));
            }
        }
    }
    if let Some(j) = n.iter().position(|h| is_joint(h)) {
        let m = Mapping { layout: Layout::Long, time, joint: Some(j), joints: vec![(String::new(), flat)] };
        return Ok((header, m, hint));
    }
    let mut joints: Vec<(String, Cols)> = vec![];
    for (i, h) in n.iter().enumerate() {
        if i == time {
            continue;
        }
        let Some((pre, role)) = SYN.iter().find_map(|&(s, r)| {
            let p = h.strip_suffix(s)?.strip_suffix('_')?;
            (!p.is_empty()).then_some((p, r))
        }) else { continue };
        let Role::Sig(r) = role else { continue };
        let name = header[i].get(..pre.len()).unwrap_or(pre).to_string();
        let k = match joints.iter().position(|(n, _)| norm(n) == pre) {
            Some(k) => k,
            None => {
                joints.push((name, Cols::default()));
                joints.len() - 1
            }
        };
        if joints[k].1.get(r).is_none() {
            joints[k].1.set(r, Some(i));
        }
    }
    if joints.is_empty() && flat != Cols::default() {
        joints.push(("joint".into(), flat));
    }
    if joints.is_empty() {
        return Err(err(ErrKind::NoColumns));
    }
    Ok((header, Mapping { layout: Layout::Wide, time, joint: None, joints }, hint))
}

fn num(s: &str, comma: bool) -> Result<f64, ()> {
    let s = s.trim().trim_matches('"');
    if s.is_empty() {
        return Ok(f64::NAN);
    }
    if comma && s.contains(',') {
        return s.replace(',', ".").parse().map_err(|_| ());
    }
    s.parse().map_err(|_| ())
}

/// Parse all rows with an explicit mapping. Never panics; errors carry the 1-based line.
pub fn parse(text: &str, m: &Mapping, hint: Option<TimeUnit>) -> Result<RawLog, ParseError> {
    let mut lines = data_lines(text);
    let (hl, head) = lines.next().ok_or(ParseError { line: 1, kind: ErrKind::Empty })?;
    let delim = detect_delim(head);
    let header: Vec<String> = head.split(delim).map(|h| h.trim().trim_matches('"').to_string()).collect();
    let comma = delim != ',';
    let mut joints: Vec<Series> = match m.layout {
        Layout::Wide => m.joints.iter().map(|(n, _)| Series { name: n.clone(), ..Default::default() }).collect(),
        Layout::Long => vec![],
    };
    if m.layout == Layout::Long && m.joint.is_none() {
        return Err(ParseError { line: hl, kind: ErrKind::NoJoint });
    }
    let (mut t0, mut rows, mut last, mut cache) = (None, 0, hl, 0usize);
    let mut cells: Vec<&str> = Vec::with_capacity(header.len());
    for (line, l) in lines {
        last = line;
        cells.clear();
        cells.extend(l.split(delim));
        let err = |kind| ParseError { line, kind };
        let cell = |c: usize| cells.get(c).copied().ok_or(err(ErrKind::MissingCell(c)));
        let get = |c: usize| -> Result<f32, ParseError> {
            let s = cell(c)?;
            num(s, comma).map(|v| v as f32).map_err(|_| err(ErrKind::NotNumber(s.trim().to_string())))
        };
        let ts = cell(m.time)?;
        let t = num(ts, comma).ok().filter(|v| v.is_finite()).ok_or(err(ErrKind::NotNumber(ts.trim().to_string())))?;
        let t = (t - *t0.get_or_insert(t)) as f32;
        let (k, cols) = match m.joint {
            Some(jc) => {
                let name = cell(jc)?.trim().trim_matches('"');
                if joints.get(cache).map_or(true, |j| j.name != name) {
                    cache = match joints.iter().position(|j| j.name == name) {
                        Some(k) => k,
                        None => {
                            joints.push(Series { name: name.to_string(), ..Default::default() });
                            joints.len() - 1
                        }
                    };
                }
                (cache, m.joints[0].1)
            }
            None => (usize::MAX, Cols::default()),
        };
        if k != usize::MAX {
            let s = &mut joints[k];
            s.t.push(t);
            for r in 0..5 {
                if let Some(c) = cols.get(r) {
                    let v = get(c)?;
                    s.col(r).push(v);
                }
            }
        } else {
            for (s, (_, cols)) in joints.iter_mut().zip(&m.joints) {
                s.t.push(t);
                for r in 0..5 {
                    if let Some(c) = cols.get(r) {
                        let v = get(c)?;
                        s.col(r).push(v);
                    }
                }
            }
        }
        rows += 1;
    }
    if rows == 0 {
        return Err(ParseError { line: last, kind: ErrKind::NoRows });
    }
    Ok(RawLog { header, mapping: m.clone(), time_hint: hint, joints, rows })
}

/// Guess the mapping, then parse.
pub fn load(text: &str) -> Result<RawLog, ParseError> {
    let (_, m, hint) = guess(text)?;
    parse(text, &m, hint)
}
