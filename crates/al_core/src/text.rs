//! Korean / English verdict, reason and fix text, plus plain-text and CSV exports.
use crate::detect::{Analysis, JointReport, Kind, Sev, KINDS};
use crate::parse::{ErrKind, ParseError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ko,
    En,
}

impl Lang {
    pub fn pick<'a>(self, ko: &'a str, en: &'a str) -> &'a str {
        if self == Lang::Ko { ko } else { en }
    }
}

impl ParseError {
    pub fn msg(&self, l: Lang) -> String {
        let what = match &self.kind {
            ErrKind::Empty => l.pick("파일이 비었어요", "the file is empty").to_string(),
            ErrKind::NoTime => l.pick("시간 열(time)을 찾지 못했어요", "no time column found").to_string(),
            ErrKind::NoColumns => l.pick("알아볼 수 있는 신호 열이 없어요", "no recognizable signal columns").to_string(),
            ErrKind::NoJoint => l.pick("관절 이름 열이 필요해요", "a joint name column is required").to_string(),
            ErrKind::NoRows => l.pick("데이터 행이 없어요", "no data rows").to_string(),
            ErrKind::NotNumber(s) => format!("{} '{s}'", l.pick("숫자가 아니에요", "not a number")),
            ErrKind::MissingCell(c) => match l {
                Lang::Ko => format!("{}번째 칸이 없어요", c + 1),
                Lang::En => format!("cell {} is missing", c + 1),
            },
        };
        match l {
            Lang::Ko => format!("{}행: {what}", self.line),
            Lang::En => format!("line {}: {what}", self.line),
        }
    }
}

pub fn sev_label(s: Sev, l: Lang) -> &'static str {
    match s {
        Sev::Ok => l.pick("정상", "OK"),
        Sev::Warn => l.pick("주의", "Caution"),
        Sev::Bad => l.pick("문제", "Problem"),
    }
}

pub fn overall_label(s: Sev, l: Lang) -> &'static str {
    match s {
        Sev::Ok => l.pick("전부 정상", "All normal"),
        Sev::Warn => l.pick("주의 필요", "Needs attention"),
        Sev::Bad => l.pick("문제 있음", "Problems found"),
    }
}

pub fn kind_label(k: Kind, l: Lang) -> &'static str {
    match k {
        Kind::Sat => l.pick("전류 포화", "Current saturation"),
        Kind::Track => l.pick("추종 오차", "Tracking error"),
        Kind::Heat => l.pick("과열", "Overheating"),
        Kind::Backlash => l.pick("백래시", "Backlash"),
        Kind::Stall => l.pick("멈춤(스톨)", "Stall"),
        Kind::Data => l.pick("데이터 품질", "Data quality"),
    }
}

pub fn fix(k: Kind, l: Lang) -> &'static str {
    match k {
        Kind::Sat => l.pick("게인·가속도 낮추기 또는 감속비/모터 상향", "Lower gains/acceleration, or a higher gear ratio / bigger motor"),
        Kind::Track => l.pick("PD 게인·피드포워드 확인", "Check PD gains and feed-forward"),
        Kind::Heat => l.pick("듀티 줄이기·냉각·전류 제한", "Reduce duty, improve cooling, limit current"),
        Kind::Backlash => l.pick("기어 백래시 점검·예압, 반전 시 보상", "Inspect gear backlash / preload, compensate on reversal"),
        Kind::Stall => l.pick("기구 걸림·브레이크·케이블 간섭 확인", "Check for jamming, brake, cable interference"),
        Kind::Data => l.pick("로거 샘플링·시간 동기 확인", "Check logger sampling and time sync"),
    }
}

/// One-line reason for a detector's result on a joint.
pub fn reason(r: &JointReport, k: Kind, l: Lang) -> String {
    let ko = l == Lang::Ko;
    let nd = || l.pick("데이터 없음", "no data").to_string();
    match k {
        Kind::Sat => r.sat.as_ref().map_or_else(nd, |s| match ko {
            true => format!("전류 포화 {}회, 최장 {:.0} ms (시간의 {:.1}%, 한계 {:.1} A)", s.count, s.longest * 1e3, s.pct, s.limit),
            false => format!("{} saturation events, longest {:.0} ms ({:.1}% of time, limit {:.1} A)", s.count, s.longest * 1e3, s.pct, s.limit),
        }),
        Kind::Track => r.track.as_ref().map_or_else(nd, |s| match ko {
            true => format!("추종 오차 최대 {:.1}°, RMS {:.2}° (기준 {:.1}°)", s.max, s.rms, s.thr),
            false => format!("tracking error max {:.1}°, RMS {:.2}° (threshold {:.1}°)", s.max, s.rms, s.thr),
        }),
        Kind::Heat => r.heat.as_ref().map_or_else(nd, |h| match (ko, h.max >= h.limit, h.minutes) {
            (true, true, _) => format!("온도 {:.1}°C, 한계 {:.0}°C 도달", h.max, h.limit),
            (false, true, _) => format!("temperature {:.1}°C reached the {:.0}°C limit", h.max, h.limit),
            (true, false, Some(m)) => format!("최고 {:.1}°C, 이 추세면 약 {m:.1}분 뒤 한계", h.max),
            (false, false, Some(m)) => format!("max {:.1}°C, limit in about {m:.1} min at this trend", h.max),
            (true, false, None) => format!("최고 {:.1}°C, 상승 추세 없음", h.max),
            (false, false, None) => format!("max {:.1}°C, no rising trend", h.max),
        }),
        Kind::Backlash => r.backlash.as_ref().map_or_else(nd, |b| match ko {
            true => format!("반전 시 데드밴드 약 {:.2}° (반전 {}회 중앙값, 허용 {:.1}°)", b.db, b.n, b.tol),
            false => format!("dead band ≈ {:.2}° on reversals (median of {}, tolerance {:.1}°)", b.db, b.n, b.tol),
        }),
        Kind::Stall => r.stall.as_ref().map_or_else(nd, |s| match ko {
            true => format!("명령은 움직이는데 위치가 멈춤 {}회, 최장 {:.2} s", s.count, s.longest),
            false => format!("{} stalls (command moves, position stuck), longest {:.2} s", s.count, s.longest),
        }),
        Kind::Data => {
            let q = &r.q;
            match ko {
                true => format!("시간 역전 {}, 공백 {} (누락 약 {}개), NaN {}개", q.nonmono, q.gaps, q.dropped, q.nan),
                false => format!("{} non-monotonic steps, {} gaps (~{} dropped), {} NaN", q.nonmono, q.gaps, q.dropped, q.nan),
            }
        }
    }
}

/// The single headline reason for a joint.
pub fn headline(r: &JointReport, l: Lang) -> String {
    r.worst.map_or_else(|| l.pick("이상 없음", "No issues").to_string(), |k| format!("{}: {}", kind_label(k, l), reason(r, k, l)))
}

pub const HONESTY_KO: &str = "규칙 기반 로그 점검 도우미예요. 임계값은 출발점이니 실제 액추에이터 사양에 맞게 바꾸세요.";
pub const HONESTY_EN: &str = "A rule-based log screening helper. Thresholds are starting points; adjust them to your actuator's spec.";

pub fn report_text(a: &Analysis, l: Lang) -> String {
    let mut s = format!("actlog — {}\n", overall_label(a.overall, l));
    if let Some(i) = a.worst {
        let r = &a.reports[i];
        s += &format!("{} {} — {}\n", l.pick("가장 큰 문제:", "Worst:"), r.name, headline(r, l));
    }
    for r in &a.reports {
        s += &format!("\n[{}] {} — {}\n", r.name, sev_label(r.sev, l), headline(r, l));
        if let Some(k) = r.worst {
            s += &format!("  {} {}\n", l.pick("조치:", "Fix:"), fix(k, l));
        }
    }
    s + "\n" + l.pick(HONESTY_KO, HONESTY_EN) + "\n"
}

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub fn findings_csv(a: &Analysis, l: Lang) -> String {
    let mut s = String::from("joint,detector,severity,events,reason,fix\n");
    for r in &a.reports {
        for k in KINDS {
            let sev = r.sev_of(k).map_or(l.pick("데이터 없음", "no data"), |v| sev_label(v, l));
            s += &format!("{},{},{},{},{},{}\n", q(&r.name), q(kind_label(k, l)), sev, r.count_of(k), q(&reason(r, k, l)), q(fix(k, l)));
        }
    }
    s
}
