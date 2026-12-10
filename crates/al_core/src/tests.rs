use crate::*;

fn near(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn parse_long_with_comments() {
    let s = "# exported\ntime,joint,pos,vel,cur,temp,cmd_pos\n0.000,a,0.1,0,1,30,0.1\n0.000,b,0.2,0,2,31,0.2\n# mid\n0.004,a,0.11,2.5,1.5,30,0.12\n0.004,b,0.21,2.5,2.5,31,0.22\n";
    let log = load(s).unwrap();
    assert_eq!(log.mapping.layout, Layout::Long);
    assert_eq!(log.joints.len(), 2);
    assert_eq!(log.joints[1].name, "b");
    assert_eq!(log.joints[0].t.len(), 2);
    assert!(near(log.joints[1].cur[1], 2.5, 1e-6));
    assert_eq!(log.joints[0].cmd.len(), 2);
    assert_eq!(log.rows, 4);
}

#[test]
fn parse_wide_semicolon_decimal_comma() {
    let s = "# w\ntimestamp_ms;knee_q;knee_dq;knee_iq;knee_temp;knee_q_des;hip_position;hip_velocity;hip_current;hip_temperature\n0;1,5;0;1;30;1,5;2;0;1;30\n4;1,6;25;1;30;1,7;2;0;1;30\n";
    let log = load(s).unwrap();
    assert_eq!(log.mapping.layout, Layout::Wide);
    let names: Vec<_> = log.joints.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, ["knee", "hip"]);
    assert!(near(log.joints[0].pos[0], 1.5, 1e-6));
    assert!(near(log.joints[0].cmd[1], 1.7, 1e-6));
    assert!(log.joints[1].cmd.is_empty());
    assert_eq!(log.time_hint, Some(TimeUnit::Ms));
}

#[test]
fn bad_cell_reports_line() {
    let s = "time,joint,pos,vel,cur,temp\n0,a,1,0,1,30\n0.1,a,abc,0,1,30\n";
    let e = load(s).unwrap_err();
    assert_eq!(e.line, 3);
    assert_eq!(e.kind, ErrKind::NotNumber("abc".into()));
    assert!(e.msg(Lang::Ko).contains("3행"));
    assert!(load("").is_err());
    assert_eq!(load("time,joint,pos\n").unwrap_err().kind, ErrKind::NoRows);
}

#[test]
fn time_unit_auto() {
    assert_eq!(TimeUnit::detect(&[0.0, 0.004, 0.008]), TimeUnit::S);
    assert_eq!(TimeUnit::detect(&[0.0, 4.0, 8.0]), TimeUnit::Ms);
    assert_eq!(TimeUnit::detect(&[0.0, 4000.0, 8000.0]), TimeUnit::Us);
}

#[test]
fn saturation_square_wave() {
    // 1 kHz; each 100-sample period: 50 at the limit, 20 off, a 2-sample spike, 28 off.
    let (mut t, mut c) = (vec![], vec![]);
    for n in 0..500 {
        let p = n % 100;
        t.push(n as f32 * 0.001);
        c.push(if p < 50 || (70..72).contains(&p) { 10.0 } else { 0.0 });
    }
    let s = saturation(&t, &c, 10.0).unwrap();
    assert_eq!(s.count, 5);
    assert!(near(s.longest, 0.050, 0.002), "{}", s.longest);
    assert!(near(s.pct, 52.0, 0.1));
    assert_eq!(s.sev(), Sev::Bad);
}

#[test]
fn tracking_rms_known() {
    let t: Vec<f32> = (0..1000).map(|i| i as f32 * 0.004).collect();
    let cmd: Vec<f32> = t.iter().map(|t| 4.0 * (std::f32::consts::TAU * t).sin()).collect();
    let tr = tracking(&t, &cmd, &vec![0.0; 1000], 3.0).unwrap();
    assert!(near(tr.rms, 4.0 / 2f32.sqrt(), 0.01), "{}", tr.rms);
    assert!(near(tr.max, 4.0, 0.01));
    assert!(!tr.ev.is_empty());
    assert_eq!(tr.sev(), Sev::Warn);
}

#[test]
fn heat_projection() {
    let t: Vec<f32> = (0..601).map(|i| i as f32).collect();
    let temp: Vec<f32> = t.iter().map(|t| 40.0 + 0.05 * t).collect();
    let h = heat(&t, &temp, 80.0).unwrap();
    assert!(near(h.minutes.unwrap(), 10.0 / 0.05 / 60.0, 0.05));
    assert_eq!(h.sev(), Sev::Warn);
    let hot: Vec<f32> = temp.iter().map(|v| v + 15.0).collect();
    assert_eq!(heat(&t, &hot, 80.0).unwrap().sev(), Sev::Bad);
    let flat = vec![40.0; 601];
    assert_eq!(heat(&t, &flat, 80.0).unwrap().minutes, None);
}

fn play(cmd: &[f32], b: f32) -> Vec<f32> {
    let mut out = cmd[0];
    cmd.iter().map(|&c| { out = out.clamp(c - b / 2.0, c + b / 2.0); out }).collect()
}

#[test]
fn backlash_estimate() {
    let cmd: Vec<f32> = (0..5000).map(|i| 10.0 * (std::f32::consts::TAU * 0.5 * i as f32 * 0.004).sin()).collect();
    let b = backlash(&cmd, &play(&cmd, 1.5)).unwrap();
    assert!(near(b.db, 1.5, 0.3), "{}", b.db);
    assert!(b.n >= 10);
    assert!(backlash(&cmd, &cmd).unwrap().db < 0.3);
}

#[test]
fn stall_detection() {
    let t: Vec<f32> = (0..750).map(|i| i as f32 * 0.004).collect();
    let cmd: Vec<f32> = t.iter().map(|t| 30.0 * t).collect();
    let stuck = |t: f32| (1.0..2.0).contains(&t);
    let pos: Vec<f32> = t.iter().map(|&t| if stuck(t) { 30.0 } else { 30.0 * t }).collect();
    let vel: Vec<f32> = t.iter().map(|&t| if stuck(t) { 0.0 } else { 30.0 }).collect();
    let cur: Vec<f32> = t.iter().map(|&t| if stuck(t) { 8.0 } else { 2.0 }).collect();
    let s = stall(&t, &cur, &vel, &cmd, &pos, 10.0, 3.0).unwrap();
    assert_eq!(s.count, 1);
    assert!(near(s.longest, 1.0, 0.02), "{}", s.longest);
    let moving = stall(&t, &vec![8.0; 750], &vec![30.0; 750], &cmd, &cmd, 10.0, 3.0).unwrap();
    assert_eq!(moving.count, 0);
}

#[test]
fn sample_verdicts() {
    let log = load(&sample_csv()).unwrap();
    assert_eq!(log.joints.len(), 6);
    let a = analyze(&log, &Config::auto(&log));
    let r = |n: &str| a.reports.iter().find(|r| r.name == n).unwrap();
    for n in ["hip_yaw", "hip_roll"] {
        assert_eq!(r(n).sev, Sev::Ok, "{n}: {:?}", r(n).worst);
    }
    assert_eq!((r("knee").sev, r("knee").worst), (Sev::Bad, Some(Kind::Sat)));
    assert_eq!(r("knee").sev_of(Kind::Track), Some(Sev::Bad));
    assert!(r("hip_pitch").sev >= Sev::Warn);
    assert_eq!(r("hip_pitch").worst, Some(Kind::Heat));
    assert!(r("ankle_pitch").sev >= Sev::Warn);
    assert_eq!(r("ankle_pitch").worst, Some(Kind::Backlash));
    assert!(near(r("ankle_pitch").backlash.as_ref().unwrap().db, 1.5, 0.3));
    assert_eq!((r("ankle_roll").sev, r("ankle_roll").worst), (Sev::Bad, Some(Kind::Stall)));
    assert_eq!(a.overall, Sev::Bad);
    let txt = report_text(&a, Lang::Ko);
    assert!(txt.contains("knee") && txt.contains("문제 있음"));
    assert_eq!(findings_csv(&a, Lang::En).lines().count(), 1 + 6 * KINDS.len());
}

fn all_finite(a: &Analysis) -> bool {
    a.reports.iter().all(|r| {
        let mut v = vec![r.q.dt];
        if let Some(s) = &r.sat { v.extend([s.pct, s.longest, s.limit]) }
        if let Some(s) = &r.track { v.extend([s.rms, s.max]) }
        if let Some(s) = &r.heat { v.extend([s.max, s.slope, s.minutes.unwrap_or(0.0)]) }
        if let Some(s) = &r.backlash { v.push(s.db) }
        if let Some(s) = &r.stall { v.push(s.longest) }
        v.iter().all(|x| x.is_finite())
    })
}

#[test]
fn degenerate_inputs_are_finite() {
    let h = "time,joint,pos,vel,cur,temp,cmd\n";
    let cases = [
        format!("{h}0,a,1,0,1,30,1\n"),
        format!("{h}{}", (0..50).map(|i| format!("{},a,1,0,1,30,1\n", i as f32 * 0.01)).collect::<String>()),
        format!("{h}0,a,nan,,1,30,1\n0.01,a,NaN,0,,30,\n0.02,a,1,0,1,,1\n"),
        format!("{h}0,a,0,0,0,0,0\n0,a,0,0,0,0,0\n"),
    ];
    for c in &cases {
        let log = load(c).unwrap();
        let a = analyze(&log, &Config::auto(&log));
        assert!(all_finite(&a), "{c}");
        let _ = report_text(&a, Lang::En);
    }
}

#[test]
fn decimate_min_max() {
    let t: Vec<f32> = (0..100).map(|i| i as f32).collect();
    let y: Vec<f32> = (0..100).map(|i| (i % 10) as f32).collect();
    let d = decimate(&t, &y, 0.0, 100.0, 10);
    assert_eq!(d.len(), 10);
    assert!(d.iter().all(|p| p[0] == 0.0 && p[1] == 9.0));
    assert!(decimate(&t, &y, 200.0, 300.0, 4)[0][0].is_nan());
}
