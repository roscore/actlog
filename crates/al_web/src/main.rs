//! actlog web UI: DOM via innerHTML + event delegation, timeline on canvas 2D.
use al_core::*;
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d as Ctx, Element, Event, HtmlCanvasElement, HtmlElement, HtmlInputElement, HtmlSelectElement};

const GUT: f64 = 72.0;
const RPAD: f64 = 10.0;
const TOP: f64 = 18.0;
const BOT: f64 = 20.0;

fn win() -> web_sys::Window {
    web_sys::window().unwrap()
}
fn doc() -> web_sys::Document {
    win().document().unwrap()
}
fn el(id: &str) -> Option<HtmlElement> {
    doc().get_element_by_id(id)?.dyn_into().ok()
}
fn set_html(id: &str, h: &str) {
    if let Some(e) = el(id) {
        e.set_inner_html(h);
    }
}
fn canvas(id: &str) -> Option<HtmlCanvasElement> {
    doc().get_element_by_id(id)?.dyn_into().ok()
}
fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o += "&amp;",
            '<' => o += "&lt;",
            '>' => o += "&gt;",
            '"' => o += "&quot;",
            '\'' => o += "&#39;",
            _ => o.push(c),
        }
    }
    o
}
fn cls(s: Sev) -> &'static str {
    match s {
        Sev::Ok => "ok",
        Sev::Warn => "warn",
        Sev::Bad => "bad",
    }
}
fn kind_col(k: Kind) -> &'static str {
    ["#9ca3af", "#b48cff", "#f5b83d", "#ff8c42", "#ff6b6b", "#4cc9f0"][k as usize]
}
fn short(k: Kind, l: Lang) -> &'static str {
    match k {
        Kind::Sat => l.pick("포화", "Sat"),
        Kind::Track => l.pick("추종", "Track"),
        Kind::Heat => l.pick("온도", "Heat"),
        Kind::Backlash => l.pick("백래시", "Lash"),
        Kind::Stall => l.pick("스톨", "Stall"),
        Kind::Data => l.pick("데이터", "Data"),
    }
}
fn nice(x: f32) -> f32 {
    let p = 10f32.powf(x.log10().floor());
    let m = x / p;
    p * if m < 1.5 { 1.0 } else if m < 3.5 { 2.0 } else if m < 7.5 { 5.0 } else { 10.0 }
}
fn dash(ctx: &Ctx, v: &[f64]) {
    let a = js_sys::Array::new();
    for x in v {
        a.push(&JsValue::from_f64(*x));
    }
    let _ = ctx.set_line_dash(&a);
}
/// Match the backing store to the CSS size × devicePixelRatio, return (ctx, css w, css h).
fn fit(c: &HtmlCanvasElement) -> Option<(Ctx, f64, f64)> {
    let dpr = win().device_pixel_ratio();
    let (w, h) = (c.client_width() as f64, c.client_height() as f64);
    let (pw, ph) = ((w * dpr) as u32, (h * dpr) as u32);
    if c.width() != pw {
        c.set_width(pw);
    }
    if c.height() != ph {
        c.set_height(ph);
    }
    let ctx: Ctx = c.get_context("2d").ok()??.dyn_into().ok()?;
    let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    ctx.clear_rect(0.0, 0.0, w, h);
    Some((ctx, w, h))
}
fn plot(ctx: &Ctx, d: &[[f32; 2]], x0: f64, y: &dyn Fn(f32) -> f64, color: &str, width: f64) {
    ctx.set_stroke_style_str(color);
    ctx.set_line_width(width);
    ctx.begin_path();
    let mut first = true;
    for (c, p) in d.iter().enumerate() {
        if p[0].is_nan() {
            continue;
        }
        let x = x0 + c as f64 + 0.5;
        if first {
            ctx.move_to(x, y(p[0]));
            first = false;
        } else {
            ctx.line_to(x, y(p[0]));
        }
        if p[1] != p[0] {
            ctx.line_to(x, y(p[1]));
        }
    }
    ctx.stroke();
}
fn download(name: &str, data: &str, mime: &str) -> Option<()> {
    let arr = js_sys::Array::of1(&JsValue::from_str(data));
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type(mime);
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&arr, &bag).ok()?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
    let a: web_sys::HtmlAnchorElement = doc().create_element("a").ok()?.dyn_into().ok()?;
    a.set_href(&url);
    a.set_download(name);
    a.click();
    // ponytail: object URL not revoked (a few KB per export); revoke on a timer if exports get large.
    Some(())
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Load,
    Events,
    Settings,
    Compare,
}

struct App {
    lang: Lang,
    name: String,
    pending: String,
    text: String,
    header: Vec<String>,
    map: Option<Mapping>,
    hint: Option<TimeUnit>,
    log: Option<RawLog>,
    cfg: Option<Config>,
    an: Option<Analysis>,
    errs: Vec<Vec<f32>>,
    err: Option<ParseError>,
    sel: usize,
    v0: f32,
    v1: f32,
    cursor: Option<f32>,
    tab: Tab,
    pin: Option<(String, Vec<JointReport>)>,
    hint_card: bool,
    ptrs: Vec<(i32, f64)>,
    pan: Option<(f64, f32, f32)>,
    pinch: Option<(f64, f64, f32, f32)>,
    grip: Option<f64>,
    status: String,
}

thread_local! {
    static APP: RefCell<App> = RefCell::new(App {
        lang: Lang::Ko, name: String::new(), pending: String::new(), text: String::new(), header: vec![], map: None, hint: None,
        log: None, cfg: None, an: None, errs: vec![], err: None, sel: 0, v0: 0.0, v1: 1.0, cursor: None,
        tab: Tab::Load, pin: None, hint_card: true, ptrs: vec![], pan: None, pinch: None, grip: None,
        status: String::new(),
    });
}

/// Borrow the app; re-entrant calls (events fired from inside a handler) are dropped.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().map(|mut a| f(&mut a)))
}

impl App {
    fn load_text(&mut self, name: String, text: String) {
        // Keep the previous file's name until the new one parses,
        // so a failed load never relabels the old analysis.
        self.pending = name;
        self.status.clear();
        match guess(&text) {
            Ok((h, m, hint)) => {
                self.header = h;
                self.hint = hint;
                self.text = text;
                self.reparse(m);
            }
            Err(e) => self.err = Some(e),
        }
    }

    fn reparse(&mut self, m: Mapping) {
        self.map = Some(m.clone());
        match parse(&self.text, &m, self.hint) {
            Ok(log) => {
                self.name = self.pending.clone();
                self.cfg = Some(Config::auto(&log));
                self.log = Some(log);
                self.err = None;
                self.reanalyze(true);
            }
            Err(e) => self.err = Some(e),
        }
    }

    fn reanalyze(&mut self, reset: bool) {
        let (Some(log), Some(cfg)) = (&self.log, &self.cfg) else { return };
        let an = analyze(log, cfg);
        self.errs = an
            .joints
            .iter()
            .map(|s| if s.cmd.is_empty() || s.pos.is_empty() { vec![] } else { s.cmd.iter().zip(&s.pos).map(|(c, p)| c - p).collect() })
            .collect();
        if reset {
            self.sel = an.worst.unwrap_or(0);
            self.v0 = 0.0;
            self.v1 = an.duration.max(0.01);
            self.cursor = None;
        }
        self.sel = self.sel.min(an.joints.len().saturating_sub(1));
        self.an = Some(an);
    }

    fn dur(&self) -> f32 {
        self.an.as_ref().map_or(1.0, |a| a.duration.max(0.01))
    }

    fn clamp_view(&mut self) {
        let d = self.dur();
        let span = (self.v1 - self.v0).clamp(0.02f32.min(d), d);
        self.v0 = self.v0.clamp(0.0, d - span);
        self.v1 = self.v0 + span;
    }

    fn zoom(&mut self, frac: f64, f: f32) {
        let frac = frac.clamp(0.0, 1.0) as f32;
        let span = self.v1 - self.v0;
        let tc = self.v0 + frac * span;
        self.v0 = tc - frac * span * f;
        self.v1 = self.v0 + span * f;
        self.clamp_view();
    }

    fn ptr(&mut self, ty: &str, id: i32, x: f64, w: f64) {
        let pw = (w - GUT - RPAD).max(1.0);
        let frac = (x - GUT) / pw;
        match ty {
            "pointerdown" => {
                self.ptrs.retain(|p| p.0 != id);
                self.ptrs.push((id, x));
                self.start_gesture();
            }
            "pointermove" => {
                if let Some(p) = self.ptrs.iter_mut().find(|p| p.0 == id) {
                    p.1 = x;
                }
                self.cursor = Some(self.v0 + frac.clamp(0.0, 1.0) as f32 * (self.v1 - self.v0));
                if let (Some((d0, m0, a, b)), [p, q]) = (self.pinch, &self.ptrs[..]) {
                    let d = (p.1 - q.1).abs().max(10.0);
                    let span = (b - a) * (d0 / d) as f32;
                    let f = ((m0 - GUT) / pw).clamp(0.0, 1.0) as f32;
                    let tc = a + f * (b - a);
                    self.v0 = tc - f * span;
                    self.v1 = self.v0 + span;
                    self.clamp_view();
                } else if let Some((x0, a, b)) = self.pan {
                    let dt = ((x - x0) / pw) as f32 * (b - a);
                    self.v0 = a - dt;
                    self.v1 = b - dt;
                    self.clamp_view();
                }
            }
            _ => {
                self.ptrs.retain(|p| p.0 != id);
                self.start_gesture();
            }
        }
    }

    fn start_gesture(&mut self) {
        self.pan = None;
        self.pinch = None;
        match self.ptrs[..] {
            [p] => self.pan = Some((p.1, self.v0, self.v1)),
            [p, q] => self.pinch = Some(((p.1 - q.1).abs().max(10.0), (p.1 + q.1) / 2.0, self.v0, self.v1)),
            _ => {}
        }
    }

    fn act(&mut self, a: &str) {
        let (k, rest) = a.split_once(':').unwrap_or((a, ""));
        match k {
            "sel" => {
                if let Ok(i) = rest.parse() {
                    self.sel = i;
                }
            }
            "tab" => {
                self.tab = match rest {
                    "events" => Tab::Events,
                    "settings" => Tab::Settings,
                    "compare" => Tab::Compare,
                    _ => Tab::Load,
                };
                if let Some(p) = el("panel") {
                    let _ = p.class_list().add_1("open");
                }
            }
            "lang" => self.lang = if self.lang == Lang::Ko { Lang::En } else { Lang::Ko },
            "sample" => {
                self.load_text("sample.csv".into(), sample_csv());
                self.hint_card = true;
            }
            "pick" => {
                if let Some(f) = el("file") {
                    f.click();
                }
            }
            "ev" => {
                let mut it = rest.split(':').filter_map(|s| s.parse::<usize>().ok());
                if let (Some(j), Some(k), Some(an)) = (it.next(), it.next(), &self.an) {
                    if let Some(e) = an.reports.get(j).and_then(|r| r.events.get(k)).copied() {
                        let pad = ((e.t1 - e.t0) * 0.5).max(0.25);
                        self.sel = j;
                        self.v0 = e.t0 - pad;
                        self.v1 = e.t1 + pad;
                        self.cursor = Some(e.t0);
                        self.clamp_view();
                    }
                }
            }
            "csv" => {
                if let Some(an) = &self.an {
                    download("actlog-findings.csv", &format!("\u{feff}{}", findings_csv(an, self.lang)), "text/csv");
                }
            }
            "copy" => {
                if let Some(an) = &self.an {
                    let _ = win().navigator().clipboard().write_text(&report_text(an, self.lang));
                    self.status = self.lang.pick("보고서를 클립보드에 복사했어요.", "Report copied to the clipboard.").into();
                }
            }
            "pin" => self.pin = self.an.as_ref().map(|a| (self.name.clone(), a.reports.clone())),
            "unpin" => self.pin = None,
            "hint" => self.hint_card = false,
            "sheet" => {
                if let Some(p) = el("panel") {
                    let _ = p.class_list().toggle("open");
                    let _ = p.style().remove_property("height");
                }
            }
            _ => {}
        }
    }

    fn set(&mut self, key: &str, v: &str) {
        let Some(cfg) = &mut self.cfg else { return };
        let f = v.trim().replace(',', ".").parse::<f32>().ok().filter(|x| x.is_finite() && *x > 0.0);
        match (key, f) {
            ("tu", _) => {
                cfg.time_unit = match v {
                    "ms" => TimeUnit::Ms,
                    "us" => TimeUnit::Us,
                    _ => TimeUnit::S,
                }
            }
            ("pu", _) => cfg.pos_deg = v == "deg",
            ("tl", Some(x)) => cfg.temp_limit = x,
            ("bt", Some(x)) => cfg.backlash_tol = x,
            ("tt", Some(x)) => cfg.track_thr = x,
            (k, Some(x)) => {
                if let Some(c) = k.strip_prefix("cl").and_then(|i| i.parse::<usize>().ok()).and_then(|i| cfg.cur_limit.get_mut(i)) {
                    *c = x;
                }
            }
            _ => return,
        }
        self.reanalyze(key == "tu");
    }

    fn remap(&mut self, key: &str, v: &str) {
        let Some(mut m) = self.map.clone() else { return };
        let c = v.parse::<usize>().ok();
        match key {
            "time" => {
                if let Some(c) = c {
                    m.time = c;
                }
            }
            "joint" => m.joint = c,
            k => {
                let mut it = k.trim_start_matches('c').split('_').filter_map(|s| s.parse::<usize>().ok());
                if let (Some(j), Some(r)) = (it.next(), it.next()) {
                    if let Some(e) = m.joints.get_mut(j) {
                        if r < 5 {
                            e.1.set(r, c);
                        }
                    }
                }
            }
        }
        self.reparse(m);
    }

    fn render(&self) {
        let l = self.lang;
        let _ = doc().document_element().map(|e| e.set_attribute("lang", l.pick("ko", "en")));
        set_html("sub", l.pick("액추에이터 로그 진단", "Actuator log check"));
        set_html("langbtn", l.pick("EN", "한국어"));
        let tabs = [("load", l.pick("불러오기", "Load"), Tab::Load), ("events", l.pick("이벤트", "Events"), Tab::Events), ("settings", l.pick("설정", "Settings"), Tab::Settings), ("compare", l.pick("비교", "Compare"), Tab::Compare)];
        set_html("tabs", &tabs.iter().map(|(k, n, t)| format!("<button data-act=\"tab:{k}\" class=\"{}\">{n}</button>", if *t == self.tab { "on" } else { "" })).collect::<String>());
        set_html("foot", &format!("{} · {}", l.pick(HONESTY_KO, HONESTY_EN), l.pick("파일은 브라우저 안에서만 처리돼요.", "Files are processed only in your browser.")));
        if let Some(h) = el("hint") {
            let _ = h.class_list().toggle_with_force("show", self.hint_card);
            h.set_inner_html(&format!(
                "<b>{}</b> {} <button data-act=\"hint\">{}</button>",
                l.pick("샘플 로그예요.", "This is a sample log."),
                l.pick("knee 전류 포화, hip_pitch 과열, ankle_pitch 백래시, ankle_roll 스톨을 일부러 넣었어요. 내 CSV를 끌어다 놓으면 바로 분석해요.", "Faults are injected on purpose: knee saturation, hip_pitch heat, ankle_pitch backlash, ankle_roll stall. Drop your own CSV to analyze it."),
                l.pick("닫기", "Dismiss")
            ));
        }
        self.render_top();
        self.render_grid();
        set_html("pane", &match self.tab {
            Tab::Load => self.pane_load(),
            Tab::Events => self.pane_events(),
            Tab::Settings => self.pane_settings(),
            Tab::Compare => self.pane_compare(),
        });
        self.draw();
    }

    fn render_top(&self) {
        let l = self.lang;
        let h = self.an.as_ref().map_or(String::new(), |a| {
            let why = a.worst.map_or_else(|| l.pick("모든 관절 이상 없음", "No issues on any joint").to_string(), |i| format!("{} · {}", esc(&a.reports[i].name), esc(&headline(&a.reports[i], l))));
            format!("<span class=\"vchip {}\">{}</span><span class=\"vr\">{why}</span>", cls(a.overall), overall_label(a.overall, l))
        });
        set_html("verdict", &h);
    }

    fn render_grid(&self) {
        let l = self.lang;
        let Some(a) = &self.an else { return set_html("grid", "") };
        let mut h = String::new();
        for (i, r) in a.reports.iter().enumerate() {
            let badges: String = KINDS
                .iter()
                .map(|&k| {
                    let (c, sym) = match r.sev_of(k) {
                        None => ("na", "–"),
                        Some(Sev::Ok) => ("ok", "✓"),
                        Some(Sev::Warn) => ("warn", "!"),
                        Some(Sev::Bad) => ("bad", "✕"),
                    };
                    let tip = if c == "na" { l.pick("데이터 없음", "no data") } else { kind_label(k, l) };
                    format!("<span class=\"bd {c}\" title=\"{tip}\">{sym} {}</span>", short(k, l))
                })
                .collect();
            let fx = r.worst.map(|k| format!("<span class=\"fx\">→ {}</span>", fix(k, l))).unwrap_or_default();
            h += &format!(
                "<button id=\"card{i}\" class=\"card {}{}\" data-act=\"sel:{i}\"><span class=\"ch\"><b>{}</b><span class=\"chip\">{}</span></span><span class=\"rs\">{}</span>{fx}<canvas id=\"sp{i}\" class=\"spark\"></canvas><span class=\"bds\">{badges}</span></button>",
                cls(r.sev),
                if i == self.sel { " sel" } else { "" },
                esc(&r.name),
                sev_label(r.sev, l),
                esc(&headline(r, l))
            );
        }
        set_html("grid", &h);
        self.sparks();
    }

    fn sparks(&self) {
        let (Some(a), Some(cfg)) = (&self.an, &self.cfg) else { return };
        for (i, s) in a.joints.iter().enumerate() {
            let Some((ctx, w, h)) = canvas(&format!("sp{i}")).and_then(|c| fit(&c)) else { continue };
            if s.cur.is_empty() || w < 2.0 {
                continue;
            }
            let lim = cfg.cur_limit.get(i).copied().unwrap_or(1.0).max(1e-3);
            let xt = |t: f32| (t / a.duration.max(1e-3)) as f64 * w;
            ctx.set_fill_style_str(kind_col(Kind::Sat));
            ctx.set_global_alpha(0.35);
            for e in a.reports[i].events.iter().filter(|e| e.kind == Kind::Sat) {
                ctx.fill_rect(xt(e.t0), 0.0, (xt(e.t1) - xt(e.t0)).max(1.5), h);
            }
            ctx.set_global_alpha(1.0);
            let d = decimate(&s.t, &s.cur, 0.0, a.duration, w as usize);
            let y = |v: f32| h / 2.0 - (v / lim) as f64 * (h / 2.0 - 1.0);
            plot(&ctx, &d, 0.0, &y, "#34d399", 1.0);
        }
    }

    fn pane_load(&self) -> String {
        let l = self.lang;
        let mut h = format!(
            "<button class=\"drop\" data-act=\"pick\"><b>{}</b><span>{}</span></button><div class=\"row\"><button data-act=\"pick\">{}</button><button data-act=\"sample\">{}</button></div><p class=\"note\">🔒 {}</p>",
            l.pick("CSV를 끌어다 놓거나 눌러서 선택", "Drop a CSV here or click to choose"),
            l.pick("쉼표·세미콜론·탭 자동 인식, # 주석 무시", "comma / semicolon / tab auto-detected, # comments skipped"),
            l.pick("파일 선택", "Choose file"),
            l.pick("샘플 로그", "Sample log"),
            l.pick("파일은 이 기기를 떠나지 않아요. 모든 분석은 브라우저 안에서 실행돼요.", "Your file never leaves this device. All analysis runs in the browser.")
        );
        if let Some(e) = &self.err {
            h += &format!("<p class=\"err\">{}</p>", esc(&e.msg(l)));
        }
        if let (Some(log), Some(a)) = (&self.log, &self.an) {
            h += &format!(
                "<p class=\"note\"><b>{}</b> · {} {} · {} {} · {:.1} s</p>",
                esc(&self.name),
                log.rows,
                l.pick("행", "rows"),
                log.joints.len(),
                l.pick("관절", "joints"),
                a.duration
            );
        }
        let Some(m) = &self.map else { return h };
        let opt = |sel: Option<usize>| {
            let mut s = format!("<option value=\"-\"{}>–</option>", if sel.is_none() { " selected" } else { "" });
            for (i, hd) in self.header.iter().enumerate() {
                s += &format!("<option value=\"{i}\"{}>{}</option>", if sel == Some(i) { " selected" } else { "" }, esc(hd));
            }
            s
        };
        h += &format!(
            "<div class=\"sec\"><h3>{} <small>{}</small></h3><label>{} <select data-map=\"time\">{}</select></label>",
            l.pick("열 매핑", "Column mapping"),
            match m.layout {
                Layout::Long => l.pick("long: 행마다 관절 1개", "long: one joint per row"),
                Layout::Wide => l.pick("wide: 관절별 열", "wide: columns per joint"),
            },
            l.pick("시간", "Time"),
            opt(Some(m.time))
        );
        if m.layout == Layout::Long {
            h += &format!("<label>{} <select data-map=\"joint\">{}</select></label>", l.pick("관절 이름", "Joint name"), opt(m.joint));
        }
        h += "<table class=\"map\"><tr><th></th><th>pos</th><th>vel</th><th>cur</th><th>temp</th><th>cmd</th></tr>";
        for (k, (name, cols)) in m.joints.iter().enumerate() {
            h += &format!("<tr><td>{}</td>", if name.is_empty() { "*".into() } else { esc(name) });
            for r in 0..5 {
                h += &format!("<td><select data-map=\"c{k}_{r}\">{}</select></td>", opt(cols.get(r)));
            }
            h += "</tr>";
        }
        h + "</table></div>"
    }

    fn pane_events(&self) -> String {
        let l = self.lang;
        let mut h = format!(
            "<div class=\"row\"><button data-act=\"csv\">{}</button><button data-act=\"copy\">{}</button></div>",
            l.pick("결과 CSV 내보내기", "Export findings CSV"),
            l.pick("보고서 복사", "Copy report")
        );
        if !self.status.is_empty() {
            h += &format!("<p class=\"note\">{}</p>", esc(&self.status));
        }
        let Some(a) = &self.an else { return h };
        let mut all: Vec<(usize, usize, &al_core::Event)> = a.reports.iter().enumerate().flat_map(|(j, r)| r.events.iter().enumerate().map(move |(k, e)| (j, k, e))).collect();
        all.sort_by(|x, y| x.2.t0.total_cmp(&y.2.t0));
        if all.is_empty() {
            return h + &format!("<p class=\"note\">{}</p>", l.pick("감지된 이벤트가 없어요.", "No events detected."));
        }
        // ponytail: list capped at 300 rows; virtualize if logs routinely exceed that.
        for (n, (j, k, e)) in all.iter().take(300).enumerate() {
            h += &format!(
                "<button class=\"ev\" id=\"ev{n}\" data-act=\"ev:{j}:{k}\"><i class=\"k{}\"></i><b>{}</b><span>{}</span><em>{:.2} s · {:.0} ms</em></button>",
                e.kind as usize,
                esc(&a.reports[*j].name),
                kind_label(e.kind, l),
                e.t0,
                (e.t1 - e.t0) * 1e3
            );
        }
        h
    }

    fn pane_settings(&self) -> String {
        let l = self.lang;
        let (Some(cfg), Some(a)) = (&self.cfg, &self.an) else { return String::new() };
        let sel = |b: bool| if b { " selected" } else { "" };
        let num = |k: &str, v: f32| format!("<input type=\"number\" step=\"any\" min=\"0\" data-set=\"{k}\" value=\"{v}\">");
        let tu = cfg.time_unit;
        let mut h = format!(
            "<div class=\"sec\"><h3>{}</h3><label>{} <select data-set=\"tu\"><option value=\"s\"{}>s</option><option value=\"ms\"{}>ms</option><option value=\"us\"{}>µs</option></select></label><label>{} <select data-set=\"pu\"><option value=\"rad\"{}>rad</option><option value=\"deg\"{}>deg</option></select></label><label>{} (°C) {}</label><label>{} (°) {}</label><label>{} (°) {}</label></div><div class=\"sec\"><h3>{}</h3>",
            l.pick("단위·임계값", "Units & thresholds"),
            l.pick("시간 단위", "Time unit"),
            sel(tu == TimeUnit::S),
            sel(tu == TimeUnit::Ms),
            sel(tu == TimeUnit::Us),
            l.pick("위치 단위", "Position unit"),
            sel(!cfg.pos_deg),
            sel(cfg.pos_deg),
            l.pick("온도 한계", "Temperature limit"),
            num("tl", cfg.temp_limit),
            l.pick("백래시 허용", "Backlash tolerance"),
            num("bt", cfg.backlash_tol),
            l.pick("추종 오차 기준", "Tracking error threshold"),
            num("tt", cfg.track_thr),
            l.pick("전류 한계 (A, 기본값 = 관측 최대 올림)", "Current limit (A, default = observed max rounded up)")
        );
        for (i, s) in a.joints.iter().enumerate() {
            h += &format!("<label>{} {}</label>", esc(&s.name), num(&format!("cl{i}"), cfg.cur_limit.get(i).copied().unwrap_or(1.0)));
        }
        h + "</div>"
    }

    fn pane_compare(&self) -> String {
        let l = self.lang;
        let mut h = format!("<div class=\"row\"><button data-act=\"pin\">{}</button>", l.pick("현재 로그를 A로 고정", "Pin current log as A"));
        if self.pin.is_some() {
            h += &format!("<button data-act=\"unpin\">{}</button>", l.pick("A 해제", "Unpin A"));
        }
        h += "</div>";
        let (Some((pn, pa)), Some(a)) = (&self.pin, &self.an) else {
            return h + &format!("<p class=\"note\">{}</p>", l.pick("게인을 바꾸기 전 로그를 A로 고정하고, 바꾼 뒤 로그를 불러오면 관절별로 비교해요.", "Pin the log from before a change as A, then load the new log to compare joint by joint."));
        };
        h += &format!("<p class=\"note\">A = {} · {} = {}</p>", esc(pn), l.pick("지금", "now"), esc(&self.name));
        h += &format!(
            "<table class=\"cmp\"><tr><th>{}</th><th>{}</th><th>{} %</th><th>RMS °</th><th>{} °C</th><th>{} °</th></tr>",
            l.pick("관절", "Joint"),
            l.pick("판정", "Verdict"),
            short(Kind::Sat, l),
            l.pick("최고", "Max"),
            l.pick("데드밴드", "Dead band")
        );
        type M = fn(&JointReport) -> Option<f32>;
        let metrics: [M; 4] = [|r| r.sat.as_ref().map(|s| s.pct), |r| r.track.as_ref().map(|s| s.rms), |r| r.heat.as_ref().map(|s| s.max), |r| r.backlash.as_ref().map(|s| s.db)];
        let tint = |x: Option<f32>, y: Option<f32>, eps: f32| match (x, y) {
            (Some(x), Some(y)) if y < x - eps => "better",
            (Some(x), Some(y)) if y > x + eps => "worse",
            _ => "",
        };
        let f = |v: Option<f32>| v.map_or("–".to_string(), |v| format!("{v:.2}"));
        for r in &a.reports {
            let p = pa.iter().find(|p| p.name == r.name);
            let ps = p.map(|p| p.sev);
            h += &format!(
                "<tr><td>{}</td><td class=\"{}\">{} → {}</td>",
                esc(&r.name),
                tint(ps.map(|s| s as u8 as f32), Some(r.sev as u8 as f32), 0.5),
                ps.map_or("–", |s| sev_label(s, l)),
                sev_label(r.sev, l)
            );
            for m in metrics {
                let (x, y) = (p.and_then(m), m(r));
                let eps = x.map_or(0.0, |x| 0.05 * x.abs().max(0.01));
                h += &format!("<td class=\"{}\">{} → {}</td>", tint(x, y, eps), f(x), f(y));
            }
            h += "</tr>";
        }
        h + "</table>"
    }

    fn draw(&self) {
        self.hud();
        let Some((ctx, w, h)) = canvas("cv").and_then(|c| fit(&c)) else { return };
        let l = self.lang;
        ctx.set_font("12px system-ui, sans-serif");
        let (Some(a), Some(cfg)) = (&self.an, &self.cfg) else { return };
        let i = self.sel;
        let (Some(s), Some(r)) = (a.joints.get(i), a.reports.get(i)) else { return };
        let lim = cfg.cur_limit.get(i).copied().unwrap_or(1.0);
        struct Tr<'a> {
            name: &'a str,
            ser: Vec<(&'a [f32], &'static str)>,
            lines: Vec<f32>,
            shade: Kind,
        }
        let mut tr = vec![];
        if !s.pos.is_empty() {
            tr.push(Tr { name: l.pick("위치 °", "pos °"), ser: vec![(&s.cmd[..], "#7c8796"), (&s.pos[..], "#60a5fa")], lines: vec![], shade: Kind::Stall });
        }
        if let Some(e) = self.errs.get(i).filter(|e| !e.is_empty()) {
            tr.push(Tr { name: l.pick("오차 °", "error °"), ser: vec![(&e[..], "#f5b83d")], lines: vec![cfg.track_thr, -cfg.track_thr], shade: Kind::Track });
        }
        if !s.vel.is_empty() {
            tr.push(Tr { name: l.pick("속도 °/s", "vel °/s"), ser: vec![(&s.vel[..], "#a78bfa")], lines: vec![], shade: Kind::Stall });
        }
        if !s.cur.is_empty() {
            tr.push(Tr { name: l.pick("전류 A", "current A"), ser: vec![(&s.cur[..], "#34d399")], lines: vec![lim, -lim], shade: Kind::Sat });
        }
        if !s.temp.is_empty() {
            tr.push(Tr { name: l.pick("온도 °C", "temp °C"), ser: vec![(&s.temp[..], "#fb923c")], lines: vec![cfg.temp_limit], shade: Kind::Heat });
        }
        if tr.is_empty() {
            return;
        }
        let pw = (w - GUT - RPAD).max(10.0);
        let th = ((h - TOP - BOT) / tr.len() as f64).max(10.0);
        let (v0, v1) = (self.v0, self.v1);
        let span = (v1 - v0).max(1e-6);
        let xt = |t: f32| GUT + ((t - v0) / span) as f64 * pw;
        for (k, t) in tr.iter().enumerate() {
            let top = TOP + k as f64 * th;
            ctx.set_fill_style_str(if k % 2 == 0 { "#131922" } else { "#10151d" });
            ctx.fill_rect(GUT, top, pw, th);
            let ds: Vec<_> = t.ser.iter().map(|(y, c)| (decimate(&s.t, y, v0, v1, pw as usize), *c)).collect();
            let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for p in ds.iter().flat_map(|d| d.0.iter()).filter(|p| !p[0].is_nan()) {
                lo = lo.min(p[0]);
                hi = hi.max(p[1]);
            }
            for &v in &t.lines {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if !lo.is_finite() {
                (lo, hi) = (0.0, 1.0);
            }
            if hi - lo < 1e-6 {
                (lo, hi) = (lo - 0.5, hi + 0.5);
            }
            let pad = (hi - lo) * 0.08;
            let (lo, hi) = (lo - pad, hi + pad);
            let y = |v: f32| top + 3.0 + (1.0 - ((v - lo) / (hi - lo)) as f64) * (th - 6.0);
            ctx.save();
            ctx.begin_path();
            ctx.rect(GUT, top, pw, th);
            ctx.clip();
            ctx.set_fill_style_str(kind_col(t.shade));
            ctx.set_global_alpha(0.16);
            for e in r.events.iter().filter(|e| e.kind == t.shade) {
                ctx.fill_rect(xt(e.t0), top, (xt(e.t1) - xt(e.t0)).max(1.5), th);
            }
            ctx.set_global_alpha(1.0);
            dash(&ctx, &[4.0, 4.0]);
            ctx.set_stroke_style_str("#ff5d5d");
            ctx.set_line_width(1.0);
            for &v in &t.lines {
                ctx.begin_path();
                ctx.move_to(GUT, y(v));
                ctx.line_to(GUT + pw, y(v));
                ctx.stroke();
            }
            if let (Kind::Heat, Some(hh)) = (t.shade, &r.heat) {
                if let Some(m) = hh.minutes {
                    dash(&ctx, &[6.0, 4.0]);
                    ctx.set_stroke_style_str("#fb923c");
                    ctx.begin_path();
                    ctx.move_to(xt(hh.t_end), y(hh.at));
                    ctx.line_to(xt(hh.t_end + m * 60.0), y(hh.limit));
                    ctx.stroke();
                }
            }
            dash(&ctx, &[]);
            for (d, c) in &ds {
                plot(&ctx, d, GUT, &y, c, 1.25);
            }
            ctx.restore();
            ctx.set_fill_style_str("#cbd5e1");
            let _ = ctx.fill_text(t.name, 6.0, top + 14.0);
            ctx.set_fill_style_str("#64748b");
            let _ = ctx.fill_text(&format!("{hi:.1}"), 6.0, top + 28.0);
            let _ = ctx.fill_text(&format!("{lo:.1}"), 6.0, top + th - 4.0);
        }
        let step = nice(span / (pw / 90.0) as f32);
        let dec = if step >= 1.0 { 0 } else if step >= 0.1 { 1 } else { 2 };
        ctx.set_fill_style_str("#64748b");
        let mut t = (v0 / step).ceil() * step;
        while t <= v1 {
            let x = xt(t);
            ctx.fill_rect(x, h - BOT, 1.0, 4.0);
            let _ = ctx.fill_text(&format!("{t:.dec$}s"), x + 2.0, h - 5.0);
            t += step;
        }
        for e in &r.events {
            let (x0, x1) = (xt(e.t0), xt(e.t1));
            if x1 >= GUT && x0 <= GUT + pw {
                ctx.set_fill_style_str(kind_col(e.kind));
                ctx.fill_rect(x0.max(GUT), 3.0, (x1.min(GUT + pw) - x0.max(GUT)).max(2.0), 10.0);
            }
        }
        if let Some(tc) = self.cursor.filter(|t| (v0..=v1).contains(t)) {
            ctx.set_fill_style_str("rgba(230,237,243,.55)");
            ctx.fill_rect(xt(tc), TOP, 1.0, h - TOP - BOT);
        }
    }

    fn hud(&self) {
        let l = self.lang;
        let txt = match (&self.an, self.cursor) {
            (Some(a), Some(tc)) => a.joints.get(self.sel).filter(|s| !s.t.is_empty()).map_or(String::new(), |s| {
                let k = s.t.partition_point(|&t| t < tc).min(s.t.len() - 1);
                let mut p = vec![format!("<b>{}</b> t {:.3} s", esc(&s.name), s.t[k])];
                let e: &[f32] = self.errs.get(self.sel).map_or(&[], |e| e);
                for (n, c, u) in [("pos", &s.pos[..], "°"), ("cmd", &s.cmd[..], "°"), ("err", e, "°"), ("vel", &s.vel[..], "°/s"), ("cur", &s.cur[..], "A"), ("temp", &s.temp[..], "°C")] {
                    if let Some(v) = c.get(k) {
                        p.push(format!("{n} {v:.2}{u}"));
                    }
                }
                p.join(" · ")
            }),
            _ => l.pick("드래그 이동 · 휠/핀치 확대 · 더블클릭 초기화 · 위쪽 색 막대 = 이벤트", "Drag to pan · wheel/pinch to zoom · double-click to reset · coloured ticks = events").into(),
        };
        set_html("hud", &txt);
    }
}

fn on(t: &web_sys::EventTarget, ty: &str, f: impl FnMut(Event) + 'static) {
    let cb = Closure::<dyn FnMut(Event)>::new(f);
    let _ = t.add_event_listener_with_callback(ty, cb.as_ref().unchecked_ref());
    cb.forget();
}

fn read_file(f: web_sys::File) {
    let Ok(r) = web_sys::FileReader::new() else { return };
    let name = f.name();
    let r2 = r.clone();
    on(&r, "load", move |_| {
        if let Some(s) = r2.result().ok().and_then(|v| v.as_string()) {
            with(|a| {
                a.hint_card = false;
                a.load_text(name.clone(), s);
                a.render();
            });
        }
    });
    let _ = r.read_as_text(&f);
}

fn target(e: &Event) -> Option<Element> {
    e.target()?.dyn_into().ok()
}

fn probe(name: &str) -> String {
    let id = if let Some(j) = name.strip_prefix("joint:") {
        with(|a| a.an.as_ref().and_then(|an| an.joints.iter().position(|s| s.name == j))).flatten().map(|i| format!("card{i}"))
    } else if name == "timeline" {
        Some("cv".into())
    } else if name == "event0" {
        with(|a| {
            if a.tab != Tab::Events {
                a.tab = Tab::Events;
                a.render();
            }
        });
        if let Some(p) = el("panel") {
            let _ = p.class_list().add_1("open");
        }
        Some("ev0".into())
    } else {
        None
    };
    id.and_then(|id| doc().get_element_by_id(&id)).map_or("null".into(), |e| {
        if name.starts_with("joint:") {
            e.scroll_into_view_with_bool(false);
        }
        let r = e.get_bounding_client_rect();
        format!("{{\"x\":{:.1},\"y\":{:.1},\"w\":{:.1},\"h\":{:.1}}}", r.x() + r.width() / 2.0, r.y() + r.height() / 2.0, r.width(), r.height())
    })
}

fn main() {
    let d: web_sys::EventTarget = doc().into();
    on(&d, "click", |e| {
        let Some(n) = target(&e).and_then(|t| t.closest("[data-act]").ok().flatten()) else { return };
        if let Some(act) = n.get_attribute("data-act") {
            with(|a| {
                a.act(&act);
                a.render();
            });
        }
    });
    on(&d, "change", |e| {
        let Some(t) = target(&e) else { return };
        if t.id() == "file" {
            if let Ok(inp) = t.dyn_into::<HtmlInputElement>() {
                if let Some(f) = inp.files().and_then(|l| l.get(0)) {
                    read_file(f);
                }
                inp.set_value("");
            }
            return;
        }
        let v = match t.dyn_ref::<HtmlSelectElement>() {
            Some(s) => s.value(),
            None => t.dyn_ref::<HtmlInputElement>().map(|i| i.value()).unwrap_or_default(),
        };
        if let Some(k) = t.get_attribute("data-set") {
            with(|a| {
                a.set(&k, &v);
                a.render();
            });
        } else if let Some(k) = t.get_attribute("data-map") {
            with(|a| {
                a.remap(&k, &v);
                a.render();
            });
        }
    });
    let body = |on_: bool| {
        if let Some(b) = doc().body() {
            let _ = b.class_list().toggle_with_force("dragging", on_);
        }
    };
    on(&d, "dragover", move |e| {
        e.prevent_default();
        body(true);
    });
    on(&d, "dragleave", move |e| {
        if e.dyn_ref::<web_sys::MouseEvent>().is_some_and(|m| m.related_target().is_none()) {
            body(false);
        }
    });
    on(&d, "drop", move |e| {
        e.prevent_default();
        body(false);
        if let Some(f) = e.dyn_ref::<web_sys::DragEvent>().and_then(|d| d.data_transfer()).and_then(|t| t.files()).and_then(|l| l.get(0)) {
            read_file(f);
        }
    });
    if let Some(cv) = el("cv") {
        for ty in ["pointerdown", "pointermove", "pointerup", "pointercancel"] {
            on(&cv, ty, move |e| {
                let (Some(p), Some(c)) = (e.dyn_ref::<web_sys::PointerEvent>(), el("cv")) else { return };
                let r = c.get_bounding_client_rect();
                if ty == "pointerdown" {
                    let _ = c.set_pointer_capture(p.pointer_id());
                }
                with(|a| {
                    a.ptr(ty, p.pointer_id(), p.client_x() as f64 - r.left(), r.width());
                    a.draw();
                });
            });
        }
        on(&cv, "wheel", |e| {
            e.prevent_default();
            let (Some(wh), Some(c)) = (e.dyn_ref::<web_sys::WheelEvent>(), el("cv")) else { return };
            let r = c.get_bounding_client_rect();
            let dy = wh.delta_y() * if wh.delta_mode() == 1 { 30.0 } else { 1.0 };
            let frac = (wh.client_x() as f64 - r.left() - GUT) / (r.width() - GUT - RPAD).max(1.0);
            with(|a| {
                a.zoom(frac, (dy * 0.0015).exp() as f32);
                a.draw();
            });
        });
        on(&cv, "dblclick", |_| {
            with(|a| {
                a.v0 = 0.0;
                a.v1 = a.dur();
                a.draw();
            });
        });
    }
    if let Some(g) = el("grip") {
        for ty in ["pointerdown", "pointermove", "pointerup", "pointercancel"] {
            on(&g, ty, move |e| {
                let (Some(p), Some(panel)) = (e.dyn_ref::<web_sys::PointerEvent>(), el("panel")) else { return };
                let y = p.client_y() as f64;
                let ih = win().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0);
                with(|a| match ty {
                    "pointerdown" => {
                        if let Some(g) = el("grip") {
                            let _ = g.set_pointer_capture(p.pointer_id());
                        }
                        a.grip = Some(y);
                    }
                    "pointermove" if a.grip.is_some() => {
                        let hgt = (ih - y).clamp(52.0, ih * 0.88);
                        let _ = panel.style().set_property("height", &format!("{hgt}px"));
                        let _ = panel.class_list().toggle_with_force("open", hgt > 80.0);
                    }
                    "pointermove" => {}
                    _ => {
                        if a.grip.take().is_some_and(|y0| (y0 - y).abs() < 6.0) {
                            a.act("sheet");
                        }
                        a.draw();
                    }
                });
            });
        }
    }
    on(&win(), "resize", |_| {
        with(|a| {
            a.sparks();
            a.draw();
        });
    });
    let pr = Closure::<dyn Fn(String) -> String>::new(|n: String| probe(&n));
    let _ = js_sys::Reflect::set(&win(), &JsValue::from_str("__actlog_probe"), pr.as_ref());
    pr.forget();
    with(|a| {
        a.load_text("sample.csv".into(), sample_csv());
        a.render();
    });
}
