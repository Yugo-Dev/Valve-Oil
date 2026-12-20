//! Reproduces upstream's own results in `testdata/`, written by `scripts/chopper_tuning_reference.py` from
//! chopper-autotune at the pinned commit: the metrics, peaks and checkpoints, the drivers' register sets and chopper
//! frequencies, the descent's path, and whole tune and verification sessions on a simulated motor.

use serde_json::Value;

use super::engine::{self, Measured, Outcome, Record, Stage, Stop};
use super::metrics;
use super::peaks::{self, Point};
use super::plan;
use super::search;
use super::setup::Setup;
use super::tmc::{self, Chopper, Hearing, Space};
use crate::phase_correction::num::SplitMix;

fn load(name: &str) -> Value {
    let path = format!("{}/src/chopper_tuning/testdata/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn fs(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(f).collect()
}

fn is(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect()
}

fn close(a: f64, b: f64, what: &str) {
    let tolerance = 1e-9 * a.abs().max(b.abs()).max(1.0);
    assert!((a - b).abs() <= tolerance, "{what}: {a} against upstream's {b}");
}

fn chopper(v: &Value) -> Chopper {
    Chopper::from_array(v)
        .or_else(|| Chopper::from_json(v))
        .unwrap_or_else(|| panic!("not registers: {v}"))
}

fn points(v: &Value) -> Vec<Point> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| Point {
            speed: p["speed"].as_i64().unwrap(),
            reason: p["reason"].as_str().unwrap().to_string(),
            uncertain: p["uncertain"].as_bool().unwrap(),
        })
        .collect()
}

/// `capture_samples` of the reference script.
fn capture_samples(case: &Value) -> Vec<metrics::Row> {
    let mut noise = SplitMix(case["seed"].as_u64().unwrap());
    let clicks: Vec<(usize, f64)> = case["clicks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c[0].as_u64().unwrap() as usize, f(&c[1])))
        .collect();
    let gap = case["gap"].as_array().map(|g| {
        let start = g[0].as_u64().unwrap() as usize;
        start..start + g[1].as_u64().unwrap() as usize
    });
    let (t0, fs_hz, scale, gravity) = (f(&case["t0"]), f(&case["fs"]), f(&case["noise"]), f(&case["gravity"]));
    let mut rows = Vec::new();
    for i in 0..case["n"].as_u64().unwrap() as usize {
        let t = t0 + i as f64 / fs_hz;
        let mut a = [0.0f64; 3];
        for tone in case["tones"].as_array().unwrap() {
            let s = f(&tone[3]) * (2.0 * std::f64::consts::PI * f(&tone[4]) * (t - t0) + f(&tone[5])).sin();
            a[0] += f(&tone[0]) * s;
            a[1] += f(&tone[1]) * s;
            a[2] += f(&tone[2]) * s;
        }
        let click = clicks.iter().find(|c| c.0 == i).map_or(0.0, |c| c.1);
        a[0] += scale * noise.noise() + click;
        a[1] += scale * noise.noise();
        a[2] += scale * noise.noise() + gravity;
        if gap.as_ref().is_some_and(|g| g.contains(&i)) {
            continue;
        }
        rows.push([t, a[0], a[1], a[2]]);
    }
    rows
}

fn check_score(score: &metrics::Score, expected: &Value, what: &str) {
    assert_eq!(
        score.samples as u64,
        expected["samples"].as_u64().unwrap(),
        "{what} samples"
    );
    assert_eq!(
        score.sample_rate_hz,
        expected["sample_rate_hz"].as_f64(),
        "{what} sample rate"
    );
    close(score.median, f(&expected["median"]), &format!("{what} median"));
    close(score.p95, f(&expected["p95"]), &format!("{what} p95"));
    close(score.rms, f(&expected["rms"]), &format!("{what} rms"));
}

#[test]
fn metrics_match_upstream() {
    let data = load("metrics.json");
    assert_eq!(f(&data["click_ratio"]), metrics::CLICK_RATIO);
    for c in data["cases"].as_array().unwrap() {
        let case = &c["case"];
        let name = case["name"].as_str().unwrap();
        let rows = capture_samples(case);
        assert_eq!(rows.len() as u64, c["count"].as_u64().unwrap(), "{name} count");
        let t_end = f(&case["t_end"]);
        if case["kind"] == "rest" {
            let rest = metrics::window(&rows, t_end - f(&case["dwell"]), t_end);
            check_score(&metrics::vibration_score(&rest), &c["score"], name);
            continue;
        }
        let (speed, accel, cruise) = (f(&case["speed"]), f(&case["accel"]), f(&case["cruise"]));
        let (a, b) = metrics::steady_window(t_end, speed, accel, cruise, plan::TRIM);
        assert_eq!([a, b], [f(&c["steady"][0]), f(&c["steady"][1])], "{name} steady window");
        let steady = metrics::window(&rows, a, b);
        assert_eq!(
            steady.len() as u64,
            c["steady_count"].as_u64().unwrap(),
            "{name} steady count"
        );
        check_score(&metrics::vibration_score(&steady), &c["score"], name);
        let travel = plan::travel_for(speed, accel, cruise);
        let duration = travel / speed + speed / accel;
        let moving = metrics::window(&rows, t_end - duration, t_end);
        assert_eq!(
            moving.len() as u64,
            c["move_count"].as_u64().unwrap(),
            "{name} move count"
        );
        let (clicks, peak) = metrics::transients(&moving);
        assert_eq!(clicks, c["transients"]["clicks"].as_u64().unwrap(), "{name} clicks");
        assert_eq!(peak, c["transients"]["peak_ratio"].as_f64(), "{name} peak ratio");
    }
}

#[test]
fn peaks_and_checkpoints_match_upstream() {
    let data = load("peaks.json");
    for case in data["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let curve: Vec<(i64, f64)> = case["curve"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c[0].as_i64().unwrap(), f(&c[1])))
            .collect();
        let magnitudes: Vec<f64> = curve.iter().map(|c| c.1).collect();
        let smoothed = peaks::smooth(&magnitudes);
        assert_eq!(smoothed, fs(&case["smoothed"]), "{name} smoothed");
        let found = peaks::find_peaks(&smoothed);
        assert_eq!(
            found.iter().map(|&i| i as i64).collect::<Vec<_>>(),
            is(&case["peaks"]),
            "{name} peaks"
        );
        let raw = peaks::find_peaks(&magnitudes);
        assert_eq!(
            raw.iter().map(|&i| i as i64).collect::<Vec<_>>(),
            is(&case["raw_peaks"]),
            "{name} raw"
        );
        let primary = peaks::recommend(&curve, &found);
        assert_eq!(primary, case["recommended"].as_i64(), "{name} recommended");
        let last = curve.last().unwrap().0;
        assert_eq!(
            plan::rising_at_edge(&curve, last, 2),
            case["rising_at_edge"].as_bool().unwrap(),
            "{name} rising"
        );
        let got = peaks::checkpoints(&curve, &fs(&case["forward"]), &fs(&case["reverse"]), primary, &[]);
        match (got, case.get("checkpoints")) {
            (Ok(points_got), Some(expected)) => assert_eq!(points_got, points(expected), "{name} checkpoints"),
            (Err(e), None) => assert_eq!(e, case["checkpoints_error"].as_str().unwrap(), "{name} error"),
            (got, _) => panic!("{name}: {got:?} against {case}"),
        }
    }
    for case in data["add_speeds"].as_array().unwrap() {
        let got = peaks::add_speeds(&points(&case["points"]), case["primary"].as_i64(), &is(&case["extra"]));
        assert_eq!(got, points(&case["result"]));
    }
    for case in data["plans"].as_array().unwrap() {
        let (low, high, step) = (
            case["min"].as_i64().unwrap(),
            case["max"].as_i64().unwrap(),
            case["step"].as_i64().unwrap(),
        );
        let (mt, accel, limit) = (f(&case["measure_time"]), f(&case["accel"]), f(&case["limit"]));
        match plan::build_speed_plan(low, high, step, mt, accel, limit) {
            Ok(p) => {
                let expected: Vec<(i64, f64)> = case["plan"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| (x[0].as_i64().unwrap(), f(&x[1])))
                    .collect();
                assert_eq!(p, expected);
            }
            Err(e) => assert_eq!(e, case["error"].as_str().unwrap()),
        }
        assert_eq!(
            plan::fit_max_speed(accel, limit, mt, step),
            case["fit_max_speed"].as_i64().unwrap()
        );
    }
    for case in data["fits"].as_array().unwrap() {
        let got = plan::fit_measure_time(
            &is(&case["speeds"]),
            f(&case["accel"]),
            f(&case["limit"]),
            f(&case["requested"]),
            case["keep_limit"].as_bool().unwrap(),
        );
        match got {
            Ok(x) => assert_eq!(x, f(&case["fit"])),
            Err(e) => assert_eq!(e, case["error"].as_str().unwrap()),
        }
    }
}

#[test]
fn drivers_and_register_sets_match_upstream() {
    let data = load("tmc.json");
    let hearing = Hearing::default();
    for (name, d) in data["drivers"].as_object().unwrap() {
        let driver = tmc::driver(name).unwrap();
        assert_eq!(driver.fclk_hz, f(&d["fclk_hz"]), "{name}");
        assert_eq!(driver.has_tpfd, d["has_tpfd"].as_bool().unwrap(), "{name}");
        assert_eq!(driver.default, chopper(&d["default"]), "{name}");
        assert_eq!(
            driver.blank_times.iter().map(|x| *x as i64).collect::<Vec<_>>(),
            is(&d["blank_times"]),
            "{name}"
        );
        assert_eq!(
            driver.slow_decay_clocks as i64,
            d["slow_decay_clocks"].as_i64().unwrap(),
            "{name}"
        );
        assert_eq!(
            driver.hysteresis_raw_max as i64,
            d["hysteresis_raw_max"].as_i64().unwrap(),
            "{name}"
        );
        let space = Space::search(&driver);
        let combos = space.combos(&driver);
        assert_eq!(combos.len() as u64, d["combo_count"].as_u64().unwrap(), "{name} combos");
        if let Some(expected) = d["combos"].as_array() {
            let got: Vec<[i32; 4]> = combos.iter().map(|c| [c.tbl, c.toff, c.hstrt, c.hend]).collect();
            let want: Vec<[i32; 4]> = expected
                .iter()
                .map(|c| {
                    let v = is(c);
                    [v[0] as i32, v[1] as i32, v[2] as i32, v[3] as i32]
                })
                .collect();
            assert_eq!(got, want, "{name} combos");
        }
        for row in d["freq"].as_array().unwrap() {
            let c = Chopper::new(
                row[0].as_i64().unwrap() as i32,
                row[1].as_i64().unwrap() as i32,
                0,
                0,
                None,
            );
            assert_eq!(tmc::chopper_freq_hz(&c, &driver), f(&row[2]), "{name} frequency {c:?}");
        }
        for probe in d["probes"].as_array().unwrap() {
            let c = chopper(&probe["registers"]);
            assert_eq!(
                tmc::validate(&c, Some(&driver)),
                probe["invalid"].as_str().map(str::to_string),
                "{name} {c:?}"
            );
            assert_eq!(
                space.outside(&c),
                probe["outside"].as_str().map(str::to_string),
                "{name} {c:?}"
            );
            if let Some(penalty) = probe["edge_penalty"].as_f64() {
                close(
                    tmc::edge_penalty(&c, &driver, &hearing),
                    penalty,
                    &format!("{name} {c:?} penalty"),
                );
                assert_eq!(
                    hearing.audible(&c, &driver),
                    probe["audible"].as_bool().unwrap(),
                    "{name} {c:?}"
                );
            }
            let nearest = space.nearest(&c, &driver);
            assert_eq!(
                nearest,
                (!probe["nearest"].is_null()).then(|| chopper(&probe["nearest"])),
                "{name} {c:?}"
            );
        }
        let starts: Vec<Chopper> = d["starts"].as_array().unwrap().iter().map(chopper).collect();
        assert_eq!(search::spanning_starts(&space, &driver), starts, "{name} starts");
        assert_eq!(
            search::descent_budget(&driver, &space) as u64,
            d["budget"].as_u64().unwrap(),
            "{name} budget"
        );
    }
    let stock = tmc::driver("tmc2240").unwrap();
    assert_eq!(
        tmc::chopper_freq_hz(&stock.default, &stock) / 1000.0,
        f(&data["stock_2240_khz"])
    );
    assert!((tmc::chopper_freq_hz(&stock.default, &stock) / 1000.0 - 40.1).abs() < 0.05);
    for s in data["scores"].as_array().unwrap() {
        let c = chopper(&s["registers"]);
        let (m, clicks) = (fs(&s["magnitudes"]), f(&s["clicks_per_move"]));
        close(
            search::heard_score(&c, &m, &stock, &hearing, clicks),
            f(&s["heard"]),
            "heard",
        );
        close(
            search::penalized_score(&c, &m, &stock, &hearing, clicks),
            f(&s["penalized"]),
            "penalized",
        );
    }
}

#[test]
fn the_descent_takes_upstreams_path() {
    let data = load("search.json");
    for case in data["cases"].as_array().unwrap() {
        let name = case["motor"].as_str().unwrap();
        let driver = tmc::driver(case["driver"].as_str().unwrap()).unwrap();
        let space = Space::search(&driver);
        let table: Vec<(Chopper, f64)> = case["evaluated"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (chopper(&Value::Array(e.as_array().unwrap()[..5].to_vec())), f(&e[5])))
            .collect();
        let begin = space.nearest(&chopper(&case["start"]), &driver).unwrap();
        assert_eq!(begin, chopper(&case["begin"]), "{name} begin");
        let mut order: Vec<Chopper> = Vec::new();
        let best = search::multi_start_descent(&driver, &space, begin, &mut |_, c| {
            if !order.contains(&c) {
                order.push(c);
            }
            table
                .iter()
                .find(|e| e.0 == c)
                .map(|e| e.1)
                .ok_or_else(|| format!("{name}: upstream never evaluated {c:?}"))
        })
        .unwrap();
        assert_eq!(
            order,
            table.iter().map(|e| e.0).collect::<Vec<_>>(),
            "{name} evaluation order"
        );
        assert_eq!(best, chopper(&case["best"]), "{name} best");
    }
}

/// The session's records from the reference's runs, and what each run was asked as.
struct Runs {
    records: Vec<Record>,
    asked: Vec<(Option<f64>, Option<f64>, Option<f64>)>,
}

fn runs(session: &Value, setup: &Setup) -> Runs {
    let mut out = Runs {
        records: Vec::new(),
        asked: Vec::new(),
    };
    for r in session["runs"].as_array().unwrap() {
        let stage = Stage::parse(r[0].as_str().unwrap()).unwrap();
        let motor = r[1]
            .as_str()
            .map(|n| setup.motors.iter().position(|m| m.name == n).unwrap());
        out.records.push(Record {
            stage,
            motor,
            registers: (!r[2].is_null()).then(|| chopper(&r[2])),
            speed: r[3].as_i64(),
            dir: r[4].as_i64().unwrap_or(0) as i32,
            result: Ok(Measured {
                median: f(&r[8]),
                p95: r[9].as_f64().unwrap_or(0.0),
                clicks: r[10].as_u64().unwrap(),
            }),
        });
        out.asked.push((r[5].as_f64(), r[6].as_f64(), r[7].as_f64()));
    }
    out
}

fn fields(c: &Option<Chopper>) -> Value {
    c.map_or(Value::Null, |c| c.fields())
}

fn check_verification(v: &engine::Verification, expected: &Value, what: &str) {
    assert_eq!(v.speeds, is(&expected["speeds"]), "{what} speeds");
    assert_eq!(v.cruise, expected["cruise"].as_f64(), "{what} cruise");
    assert_eq!(v.accel, f(&expected["accel"]), "{what} accel");
    assert_eq!(v.original.fields(), expected["original"], "{what} original");
    assert_eq!(v.candidate.fields(), expected["candidate"], "{what} candidate");
    let result = &expected["result"];
    let s = &v.summary;
    assert_eq!(s.outcome, result["outcome"].as_str().unwrap(), "{what} outcome");
    assert_eq!(s.verdict, result["verdict"].as_str().unwrap(), "{what} verdict");
    assert_eq!(Value::from(s.issues.clone()), result["issues"], "{what} issues");
    assert_eq!(Value::from(s.lines.clone()), result["lines"], "{what} lines");
    assert_eq!(s.noise_floor_p95, result["noise_floor_p95"].as_f64(), "{what} floor");
    let expected_points = result["comparisons"].as_array().unwrap();
    assert_eq!(s.points.len(), expected_points.len(), "{what} points");
    for (p, e) in s.points.iter().zip(expected_points) {
        assert_eq!(p.speed, e["speed"].as_i64().unwrap(), "{what}");
        assert_eq!(p.direction(), e["direction"].as_str().unwrap(), "{what}");
        assert_eq!(p.change_pct, f(&e["change_pct"]), "{what} change");
        assert_eq!(p.round_pct, fs(&e["round_pct"]), "{what} rounds");
        assert_eq!(p.trend, e["trend"].as_str().unwrap(), "{what} trend");
        assert_eq!(
            p.clicks_selected,
            e["clicks"]["selected"].as_u64().unwrap(),
            "{what} clicks"
        );
        assert_eq!(
            p.clicks_reference,
            e["clicks"]["reference"].as_u64().unwrap(),
            "{what} clicks"
        );
    }
}

fn check_tune_motor(m: &engine::MotorResult, e: &Value) {
    let what = m.name.as_str();
    assert_eq!(m.geometry.limit, f(&e["limit"]), "{what} limit");
    assert_eq!(m.geometry.cap, e["cap"].as_i64().unwrap(), "{what} cap");
    assert_eq!(m.geometry.accel, f(&e["accel"]), "{what} accel");
    let scan = &e["scan"];
    let s = &m.scan;
    assert_eq!(
        s.curve.iter().map(|c| c.0).collect::<Vec<_>>(),
        is(&scan["speeds"]),
        "{what} scan speeds"
    );
    assert_eq!(
        s.curve.iter().map(|c| c.1).collect::<Vec<_>>(),
        fs(&scan["magnitude"]),
        "{what} magnitudes"
    );
    assert_eq!(s.smoothed, fs(&scan["smoothed"]), "{what} smoothed");
    assert_eq!(s.peaks, is(&scan["peaks"]), "{what} peaks");
    assert_eq!(s.peak, scan["peak"].as_i64(), "{what} peak");
    assert_eq!(s.loudest, scan["loudest"].as_i64(), "{what} loudest");
    let extended: Vec<[i64; 2]> = scan["extended"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            let v = is(x);
            [v[0], v[1]]
        })
        .collect();
    assert_eq!(s.extended, extended, "{what} extended");
    assert_eq!(s.checkpoints, points(&scan["checkpoints"]), "{what} checkpoints");
    assert_eq!(s.incomplete, scan["incomplete"].as_bool().unwrap(), "{what} incomplete");
    let outcome = match m.outcome {
        Some(Outcome::Saved) => "saved",
        Some(Outcome::Kept) => "kept",
        Some(Outcome::NoPeak) => "no_peak",
        Some(Outcome::NoRoom) => "no_room",
        other => panic!("{what}: {other:?}"),
    };
    assert_eq!(outcome, e["outcome"].as_str().unwrap(), "{what} outcome");
    if outcome == "no_peak" || outcome == "no_room" {
        return;
    }
    assert_eq!(m.measure_time, e["measure_time"].as_f64(), "{what} measure time");
    assert_eq!(m.travel, e["travel"].as_f64(), "{what} travel");
    assert_eq!(m.budget as u64, e["budget"].as_u64().unwrap(), "{what} budget");
    let candidates = e["candidates"].as_array().unwrap();
    assert_eq!(m.candidates.len(), candidates.len(), "{what} candidates");
    for (c, x) in m.candidates.iter().zip(candidates) {
        assert_eq!(c.registers.fields(), x["registers"], "{what} candidate");
        assert_eq!(c.magnitudes, fs(&x["magnitudes"]), "{what} candidate magnitudes");
        assert_eq!(c.clicks, x["clicks"].as_u64().unwrap(), "{what} candidate clicks");
        close(c.score, f(&x["score"]), &format!("{what} candidate score"));
    }
    assert_eq!(fields(&m.descent_best), e["descent_best"], "{what} descent best");
    let validated: Vec<Value> = m.validated.iter().map(|c| c.fields()).collect();
    assert_eq!(Value::from(validated), e["validated"], "{what} validated");
    assert_eq!(fields(&m.winner), e["winner"], "{what} winner");
    let rounds = e["rounds"].as_array().unwrap();
    assert_eq!(m.rounds.len(), rounds.len(), "{what} rounds");
    for ((c, rows), x) in m.rounds.iter().zip(rounds) {
        assert_eq!(c.fields(), x["registers"], "{what} round registers");
        let expected = x["rounds"].as_array().unwrap();
        assert_eq!(rows.len(), expected.len(), "{what} rounds");
        for (r, y) in rows.iter().zip(expected) {
            assert_eq!(r.iteration as u64, y["iteration"].as_u64().unwrap(), "{what} iteration");
            assert_eq!(r.magnitudes, fs(&y["magnitudes"]), "{what} round magnitudes");
            assert_eq!(r.magnitude, f(&y["magnitude"]), "{what} round magnitude");
            assert_eq!(r.clicks, y["clicks"].as_u64().unwrap(), "{what} round clicks");
            close(r.score, f(&y["score"]), &format!("{what} round score"));
        }
    }
    assert_eq!(fields(&m.chosen), e["chosen"], "{what} chosen");
    assert_eq!(m.kept, e["kept"].as_bool().unwrap(), "{what} kept");
    assert_eq!(m.current.fields(), e["current"], "{what} current");
    assert_eq!(m.left_out, e["left_out"].as_str().unwrap(), "{what} left out");
    let c = m.comparison.as_ref().unwrap();
    let x = &e["comparison"];
    assert_eq!(fields(&c.current), x["current"], "{what} comparison current");
    assert_eq!(c.yours, fs(&x["yours"]), "{what} yours");
    assert_eq!(c.defaults, fs(&x["defaults"]), "{what} defaults");
    assert_eq!(c.selected, fs(&x["selected"]), "{what} selected");
    assert_eq!(
        c.directions.map(|d| d.to_vec()),
        x.get("directions").map(fs),
        "{what} directions"
    );
    assert_eq!(
        c.lower_by_direction
            .map(|d| d.iter().map(|x| *x as i64).collect::<Vec<_>>()),
        x.get("lower_by_direction").map(is),
        "{what} lower by direction"
    );
    assert_eq!(m.reason, e["reason"].as_str().unwrap(), "{what} reason");
    match (&m.verify, e["verify"].is_null()) {
        (None, true) => {}
        (Some(v), false) => check_verification(v, &e["verify"], &format!("{what} verify")),
        (v, _) => panic!("{what}: verification {v:?} against {}", e["verify"]),
    }
}

/// Replays a whole reference session. Every run is the one upstream made, and every result is upstream's.
fn check_session(session: &Value) {
    let name = session["name"].as_str().unwrap();
    let setup = Setup::parse(&session["setup"]).unwrap();
    let runs = runs(session, &setup);
    let (engine, stop) = engine::replay(&setup, &runs.records);
    assert_eq!(stop, None, "{name}: the session stopped");
    assert_eq!(engine.pos, runs.records.len(), "{name}: runs consumed");
    assert_eq!(engine.asked.len(), runs.asked.len(), "{name}: requests");
    for (k, (r, (cruise, travel, accel))) in engine.asked.iter().zip(&runs.asked).enumerate() {
        match r.stage {
            Stage::Rest => assert_eq!(Some(r.cruise), *cruise, "{name} run {k} dwell"),
            _ => {
                close(r.cruise, cruise.unwrap(), &format!("{name} run {k} cruise"));
                close(r.travel, travel.unwrap(), &format!("{name} run {k} travel"));
                close(r.accel, accel.unwrap(), &format!("{name} run {k} accel"));
            }
        }
    }
    let rest = engine.rest.unwrap();
    assert_eq!(rest.median, f(&session["rest"]["median_magnitude"]), "{name} rest");
    for (i, m) in engine.motors.iter().enumerate() {
        let e = &session["motors"][&m.name];
        if setup.motors[i].previous.is_some() {
            assert_eq!(m.geometry.limit, f(&e["limit"]), "{name} limit");
            check_verification(m.verify.as_ref().unwrap(), e, &format!("{name} {}", m.name));
        } else {
            check_tune_motor(m, e);
        }
    }
    // Part way through, the replay stops at the run upstream made next.
    for k in [
        0,
        1,
        runs.records.len() / 3,
        runs.records.len() / 2,
        runs.records.len() - 1,
    ] {
        let (_, stop) = engine::replay(&setup, &runs.records[..k]);
        match stop {
            Some(Stop::Need(r)) => {
                let want = &runs.records[k];
                assert_eq!(
                    (r.stage, r.motor, r.speed, r.dir, r.registers),
                    (want.stage, want.motor, want.speed, want.dir, want.registers),
                    "{name} run {k}"
                );
            }
            other => panic!("{name} at {k}: {other:?}"),
        }
    }
}

#[test]
fn whole_sessions_match_upstream() {
    let data = load("session.json");
    let sessions = data["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 3);
    for session in sessions {
        check_session(session);
    }
}
