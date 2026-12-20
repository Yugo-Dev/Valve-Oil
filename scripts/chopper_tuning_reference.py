#!/usr/bin/env python3
"""Upstream's numbers for the chopper tuning analysis's parity tests (rust/vo-services/src/chopper_tuning/).

Runs chopper-autotune's own Python (anton-vinogradov/chopper-autotune, MIT, pinned at
b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0) on synthetic data and writes what it computes to
rust/vo-services/src/chopper_tuning/testdata/:

- metrics.json: synthetic captures, given as a spec both sides turn into the same samples, with upstream's steady
  window, vibration score and clicks of each (`collect.steady_window`, `metrics.window`, `metrics.vibration_score`,
  `metrics.transients`)
- peaks.json: scan curves with upstream's smoothing, peaks, recommendation, checkpoints and edge check
  (`peaks`, `find_speed.rising_at_edge`), and its speed plans and cruise fits (`find_speed.build_speed_plan`,
  `fit_max_speed`, `collect.fit_measure_time`)
- tmc.json: each driver's search space, validity, chopper frequencies, edge penalties, nearest combos, descent seeds
  and budget (`tmc`, `search`)
- search.json: upstream's multi-start descent on a noiseless surface, with every combo it measured in order
- session.json: whole sessions on scripts/chopper_tuning_simulate.py's simulated motors. Upstream's own speed sweep,
  descent, validation, back-to-back rounds and winner report run here (`find_speed.run_sweep`, `collect.run_descent`,
  `collect.validate_top`, `collect.report_winner`), with its measurement replaced by the simulated motor, as
  upstream's tests/test_validate.py does. The glue that runs them in order follows `find_speed.scan` (the extension),
  `tune.run_tune` (seeding the second motor) and `verify._measure` (the verification rounds). The save decision is
  `review.autosave_reason` per motor, and with checkpoints `verification_report.summarize`'s outcome. Each session
  lists every run in order with its simulated score, and what upstream decided.

    uv run --with numpy python3 -I scripts/chopper_tuning_reference.py <upstream checkout> [--check]

--check compares with the committed files instead of writing them.
"""
from __future__ import annotations

import argparse
import contextlib
import io
import json
import math
import random
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

PINNED = "b569440cba6c5b975436d9fe27467b4ab4621a7b"
REPO_ROOT = Path(__file__).resolve().parents[1]
TESTDATA = REPO_ROOT / "rust/vo-services/src/chopper_tuning/testdata"
MASK = (1 << 64) - 1
REST_DWELL = 1.25
# a session's run: its stage, motor (null for rest), registers, motor speed and direction, cruise (the dwell for rest),
# travel, motor acceleration, and the simulated median magnitude, 95th percentile (rest only) and clicks
RUN_FIELDS = ["stage", "motor", "registers", "speed", "dir", "cruise", "travel", "accel", "median", "p95", "clicks"]

sys.path.insert(0, str(REPO_ROOT))
from scripts import chopper_tuning_simulate as sim  # noqa: E402


# ------------------------------------------------------------------ upstream
class Upstream:
    """Upstream's modules, imported from the checkout."""

    def __init__(self, checkout: Path):
        sys.path.insert(0, str(checkout))
        import chopper_autotune
        from chopper_autotune import (check_results, cli, collect, dataset, find_speed, metrics, peaks, review,
                                      search, tmc, tune, verification_report, verify)
        if chopper_autotune.__version__ != "0.3.0":
            raise SystemExit("the checkout isn't chopper-autotune 0.3.0")
        self.check_results, self.cli, self.collect, self.dataset = check_results, cli, collect, dataset
        self.find_speed, self.metrics, self.peaks, self.review = find_speed, metrics, peaks, review
        self.search, self.tmc, self.tune, self.verification_report, self.verify = (search, tmc, tune,
                                                                                   verification_report, verify)


# --------------------------------------------------------- shared randomness
def splitmix(state: int) -> tuple[int, int]:
    """splitmix64: (next state, output). The Rust tests use the same generator."""
    state = (state + 0x9E3779B97F4A7C15) & MASK
    z = state
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
    return state, z ^ (z >> 31)


class Noise:
    """Values of unit variance, uniform on [-sqrt(3), sqrt(3)]."""

    def __init__(self, seed: int):
        self.state = seed & MASK

    def next(self) -> float:
        self.state, z = splitmix(self.state)
        return (2.0 * ((z >> 11) * (1.0 / 9007199254740992.0)) - 1.0) * math.sqrt(3.0)


# ------------------------------------------------------- synthetic captures
def travel_for(speed: float, accel: float, cruise: float) -> float:
    return speed * speed / accel + speed * cruise


METRIC_CASES = [
    {"name": "stroke_64", "kind": "stroke", "seed": 21, "fs": 1600.0, "t0": 50.0, "n": 2400, "speed": 64.0,
     "accel": 2000.0, "cruise": 1.25, "t_end": 51.4, "gravity": 9810.0, "noise": 30.0,
     "tones": [[1.0, 0.4, 0.1, 900.0, 137.0, 0.3], [0.2, 1.0, 0.0, 250.0, 41.0, 1.1]], "clicks": [], "gap": None},
    {"name": "stroke_104_even", "kind": "stroke", "seed": 22, "fs": 1598.5, "t0": 80.0, "n": 2300,
     "speed": 104.0, "accel": 2000.0, "cruise": 1.25, "t_end": 81.38, "gravity": 9806.0, "noise": 25.0,
     "tones": [[0.7, 0.7, 0.0, 600.0, 209.0, 2.0]], "clicks": [], "gap": None},
    {"name": "stroke_clicks", "kind": "stroke", "seed": 23, "fs": 1600.0, "t0": 120.0, "n": 2000,
     "speed": 40.0, "accel": 2000.0, "cruise": 1.0, "t_end": 121.1, "gravity": 9810.0, "noise": 20.0,
     "tones": [[1.0, 0.0, 0.2, 300.0, 88.0, 0.0]],
     "clicks": [[180, 9000.0], [181, 9000.0], [600, -8000.0], [1300, 7000.0], [1301, 30.0], [1302, 7500.0]],
     "gap": None},
    {"name": "stroke_gap", "kind": "stroke", "seed": 24, "fs": 1600.0, "t0": 200.0, "n": 2200, "speed": 72.0,
     "accel": 1414.2, "cruise": 0.8, "t_end": 201.2, "gravity": 9810.0, "noise": 35.0,
     "tones": [[0.5, 0.5, 0.5, 700.0, 150.0, 1.7]], "clicks": [[1500, 20000.0]], "gap": [900, 60]},
    {"name": "rest", "kind": "rest", "seed": 25, "fs": 1600.0, "t0": 300.0, "n": 2300, "dwell": 1.25,
     "t_end": 301.35, "gravity": 9810.0, "noise": 25.0, "tones": [[1.0, 1.0, 0.0, 8.0, 50.0, 0.0]], "clicks": [],
     "gap": None},
]


def capture_samples(case: dict) -> np.ndarray:
    """The case's samples: time, x, y, z. reference.rs computes the same numbers in the same order."""
    noise = Noise(case["seed"])
    clicks = {index: amp for index, amp in case["clicks"]}
    skip = range(case["gap"][0], case["gap"][0] + case["gap"][1]) if case["gap"] else range(0)
    rows = []
    for i in range(case["n"]):
        t = case["t0"] + i / case["fs"]
        a = [0.0, 0.0, 0.0]
        for ax, ay, az, amp, hz, phase in case["tones"]:
            s = amp * math.sin(2.0 * math.pi * hz * (t - case["t0"]) + phase)
            a[0] += ax * s
            a[1] += ay * s
            a[2] += az * s
        a[0] += case["noise"] * noise.next() + clicks.get(i, 0.0)
        a[1] += case["noise"] * noise.next()
        a[2] += case["noise"] * noise.next() + case["gravity"]
        if i in skip:
            continue
        rows.append([t, a[0], a[1], a[2]])
    return np.array(rows, dtype=float)


def score_json(score: dict) -> dict:
    return {"samples": score["samples"], "sample_rate_hz": score["sample_rate_hz"],
            "median": score["median_magnitude"], "p95": score["p95_magnitude"], "rms": score["rms"]}


def metrics_reference(up: Upstream) -> dict:
    cases = []
    for case in METRIC_CASES:
        data = capture_samples(case)
        out = {"case": case, "count": int(len(data))}
        if case["kind"] == "rest":
            rest = up.metrics.window(data, case["t_end"] - case["dwell"], case["t_end"])
            out["score"] = score_json(up.metrics.vibration_score(rest, 0.0))
        else:
            travel = travel_for(case["speed"], case["accel"], case["cruise"])
            duration = travel / case["speed"] + case["speed"] / case["accel"]
            steady = up.collect.steady_window(case["t_end"], case["speed"], case["accel"], case["cruise"], 0.1)
            sliced = up.metrics.window(data, *steady)
            move = up.metrics.window(data, case["t_end"] - duration, case["t_end"])
            out.update(steady=list(steady), steady_count=int(len(sliced)), move_count=int(len(move)),
                       score=score_json(up.metrics.vibration_score(sliced, 0.0)),
                       transients=up.metrics.transients(move))
        cases.append(out)
    counts = [c["steady_count"] for c in cases if "steady_count" in c]
    assert any(n % 2 == 0 for n in counts) and any(n % 2 == 1 for n in counts), counts
    return {"cases": cases, "click_ratio": up.metrics.CLICK_RATIO}


# --------------------------------------------------------------------- peaks
def simulated_curve(motor: str, speeds: list[int], seed: int, registers=None) -> tuple[list, list, list]:
    rng = random.Random(seed)
    registers = registers or sim.STOCK
    forward, reverse = [], []
    for speed in speeds:
        forward.append(sim.score(motor, registers, speed, 1, rng)["median_magnitude"])
        reverse.append(sim.score(motor, registers, speed, -1, rng)["median_magnitude"])
    curve = [[s, (f + r) / 2] for s, f, r in zip(speeds, forward, reverse)]
    return curve, forward, reverse


def handmade(values: list[float], start: int = 20, step: int = 2, skew: float = 0.0) -> tuple[list, list, list]:
    speeds = [start + step * i for i in range(len(values))]
    forward = [v * (1.0 + skew * ((i % 3) - 1)) for i, v in enumerate(values)]
    reverse = [2 * v - f for v, f in zip(values, forward)]
    return [[s, v] for s, v in zip(speeds, values)], forward, reverse


def peaks_reference(up: Upstream) -> dict:
    p = up.peaks
    default = list(range(20, 121, 2))
    curves = {
        "stepper_x": simulated_curve("stepper_x", default, 1),
        "stepper_y": simulated_curve("stepper_y", default, 2),
        "flat": simulated_curve("flat", default, 3),
        "quiet": simulated_curve("quiet", default, 4),
        "rising": simulated_curve("rising", default, 5),
        "rising_extended": simulated_curve("rising", list(range(20, 161, 2)), 6),
        "two_peaks_plateau": handmade([100, 120, 150, 150, 120, 110, 105, 130, 170, 171, 171, 140, 100, 90]),
        "spike": handmade([100, 101, 99, 100, 400, 100, 101, 100, 99, 102, 100]),
        "edge_low": handmade([300, 250, 200, 180, 170, 160, 150, 155, 152, 150]),
        "edge_high": handmade([100, 110, 120, 130, 140, 150, 160, 170, 180, 200]),
        "one_sided": handmade([100, 105, 130, 200, 140, 110, 104, 100, 98, 120, 150, 125, 101, 99], skew=0.6),
        "short": handmade([100, 200]),
        "level": handmade([100, 100, 100, 100, 100]),
        "weak_and_strong": handmade([80, 95, 140, 96, 90, 92, 100, 110, 240, 300, 250, 120, 100]),
    }
    cases = []
    for name, (curve, forward, reverse) in curves.items():
        magnitudes = [m for _, m in curve]
        smoothed = p.smooth(magnitudes)
        found = p.find_peaks(smoothed)
        primary = p.recommend([tuple(c) for c in curve], found)
        out = {"name": name, "curve": curve, "forward": forward, "reverse": reverse, "smoothed": smoothed,
               "peaks": found, "recommended": primary,
               "rising_at_edge": up.find_speed.rising_at_edge([tuple(c) for c in curve], curve[-1][0], 2)}
        try:
            out["checkpoints"] = p.checkpoints([tuple(c) for c in curve], forward, reverse, primary)
        except ValueError as error:
            out["checkpoints_error"] = str(error)
        out["raw_peaks"] = p.find_peaks(magnitudes)
        cases.append(out)
    added = [
        {"points": [], "primary": 64, "extra": []},
        {"points": [{"speed": 104, "reason": "peak", "uncertain": False}], "primary": 64, "extra": [30, 104]},
        {"points": [{"speed": 64, "reason": "tuning speed, peak", "uncertain": False}], "primary": 64, "extra": []},
    ]
    for case in added:
        case["result"] = p.add_speeds(case["points"], case["primary"], case["extra"])

    class Args:
        def __init__(self, low, high, step, measure_time):
            self.min_speed, self.max_speed, self.step, self.measure_time = low, high, step, measure_time
    plans = []
    for low, high, step, measure_time, accel, limit in [(20, 120, 2, 1.0, 2000.0, 591.9), (20, 120, 2, 1.0, 700.0, 80.0),
                                                        (20, 120, 2, 1.0, 2000.0, 60.0), (122, 160, 2, 1.0, 700.0, 300.0),
                                                        (20, 120, 2, 1.0, 2000.0, 4.0)]:
        out = {"min": low, "max": high, "step": step, "measure_time": measure_time, "accel": accel, "limit": limit}
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                out["plan"] = [list(x) for x in up.find_speed.build_speed_plan(Args(low, high, step, measure_time),
                                                                               accel, limit)]
        except SystemExit as error:
            out["error"] = str(error)
        out["fit_max_speed"] = up.find_speed.fit_max_speed(accel, limit, measure_time, step)
        plans.append(out)
    fits = []
    for speeds, accel, limit, requested, keep in [([64], 2000.0, 591.9, 1.25, False), ([136], 700.0, 200.0, 1.25, False),
                                                 ([136], 700.0, 120.0, 1.25, False), ([64, 104], 2000, 140.0, 1.25, True),
                                                 ([64, 104], 2000, 140.0, 1.25, False), ([120], 2000.0, 40.0, 1.25, True)]:
        out = {"speeds": speeds, "accel": accel, "limit": limit, "requested": requested, "keep_limit": keep}
        try:
            out["fit"] = up.collect.fit_measure_time(speeds, accel, limit, requested, keep_limit=keep)
        except SystemExit as error:
            out["error"] = str(error)
        fits.append(out)
    return {"cases": cases, "add_speeds": added, "plans": plans, "fits": fits}


# ----------------------------------------------------------------------- tmc
def chopper_json(c) -> dict:
    return c.fields()


def tmc_reference(up: Upstream) -> dict:
    t = up.tmc
    out = {"search_space": t.SEARCH_SPACE.manifest_fields(), "drivers": {}}
    probes = [t.Chopper(*x) for x in [(2, 3, 5, 2, 4), (0, 1, 0, 0), (1, 1, 3, 0), (2, 1, 0, 0), (3, 15, 7, 15),
                                       (3, 8, 7, 11), (1, 8, 7, 10), (0, 4, 3, 3), (1, 4, 3, 16), (4, 3, 5, 2),
                                       (2, 0, 5, 2), (2, 3, 8, 2), (2, 3, 7, 12, 16), (1, 1, 3, 15), (1, 8, 0, 0),
                                       (2, 3, 5, 0), (1, 4, 0, 7), (2, 4, 3, 3), (1, 4, 6, 9), (3, 2, 7, 9)]]
    for name, driver in t.DRIVERS.items():
        space = t.Space(t.SEARCH_SPACE.tbl, t.SEARCH_SPACE.toff, t.SEARCH_SPACE.hstrt, t.SEARCH_SPACE.hend,
                        t.SEARCH_SPACE.tpfd if driver.has_tpfd else None, t.SEARCH_SPACE.max_hysteresis)
        combos = space.combos(driver)
        hearing = t.Hearing()
        entry = {
            "fclk_hz": driver.fclk_hz, "has_tpfd": driver.has_tpfd, "default": chopper_json(driver.default),
            "blank_times": list(driver.blank_times), "slow_decay_clocks": driver.slow_decay_clocks,
            "hysteresis_raw_max": driver.hysteresis_raw_max,
            "combos": [[c.tbl, c.toff, c.hstrt, c.hend] for c in combos] if name in ("2240", "2660") else None,
            "combo_count": len(combos),
            "freq": [[tbl, toff, t.chopper_freq_hz(t.Chopper(tbl, toff, 0, 0), driver)]
                     for tbl in range(4) for toff in range(1, 16)],
            "probes": [{"registers": [c.tbl, c.toff, c.hstrt, c.hend, c.tpfd],
                        "invalid": t.validate(c, driver), "outside": space.outside(c),
                        "edge_penalty": t.edge_penalty(c, driver, hearing) if 0 <= c.tbl <= 3 else None,
                        "audible": hearing.audible(c, driver) if 0 <= c.tbl <= 3 else None,
                        "nearest": (lambda n: None if n is None else [n.tbl, n.toff, n.hstrt, n.hend, n.tpfd])(
                            space.nearest(c, driver))} for c in probes],
            "starts": [[c.tbl, c.toff, c.hstrt, c.hend, c.tpfd] for c in up.search._spanning_starts(space, driver)],
            "budget": up.search.descent_budget(driver, space, hearing=hearing),
        }
        out["drivers"]["tmc" + name] = entry
    stock = t.DRIVERS["2240"].default
    out["stock_2240_khz"] = t.chopper_freq_hz(stock, t.DRIVERS["2240"]) / 1000
    scores = []
    for combo, magnitudes, clicks in [((2, 3, 5, 2, 4), [1000.0, 1040.0], 0.0), ((1, 8, 3, 6, 4), [900.0, 910.0], 0.5),
                                      ((1, 4, 3, 6, 7), [700.0, 701.0, 702.5], 0.0), ((3, 1, 7, 10, 0), [650.0], 2.0)]:
        c = t.Chopper(*combo)
        driver = t.DRIVERS["2240"]
        scores.append({"registers": list(combo), "magnitudes": magnitudes, "clicks_per_move": clicks,
                       "heard": up.search.heard_score(c, magnitudes, driver, t.Hearing(), clicks),
                       "penalized": up.search.penalized_score(c, magnitudes, driver, t.Hearing(), clicks)})
    out["scores"] = scores
    return out


# -------------------------------------------------------------------- search
def search_reference(up: Upstream) -> dict:
    t = up.tmc
    cases = []
    for driver_name, motor, start in [("2240", "stepper_x", (2, 3, 5, 2, 4)), ("2240", "stepper_y", (1, 4, 3, 6, 7)),
                                      ("2209", "rising", (2, 3, 5, 0, None)), ("2209", "flat", (0, 4, 3, 3, None))]:
        driver = t.DRIVERS[driver_name]
        space = t.Space(t.SEARCH_SPACE.tbl, t.SEARCH_SPACE.toff, t.SEARCH_SPACE.hstrt, t.SEARCH_SPACE.hend,
                        t.SEARCH_SPACE.tpfd if driver.has_tpfd else None, t.SEARCH_SPACE.max_hysteresis)
        hearing = t.Hearing()
        order = []
        cache = {}

        def evaluate(combo):
            if combo not in cache:
                fields = dict(combo.fields())
                magnitudes = [sim.expected(motor, fields, 64.0, 1), sim.expected(motor, fields, 64.0, -1)]
                cache[combo] = up.search.penalized_score(combo, magnitudes, driver, hearing,
                                                         1.0 if sim.clicky(fields) else 0.0)
                order.append([combo.tbl, combo.toff, combo.hstrt, combo.hend, combo.tpfd, cache[combo]])
            return cache[combo]
        begin = space.nearest(t.Chopper(*start), driver)
        best = up.search.multi_start_descent(driver, space, begin, evaluate)
        cases.append({"driver": "tmc" + driver_name, "motor": motor, "start": list(start),
                      "begin": [begin.tbl, begin.toff, begin.hstrt, begin.hend, begin.tpfd],
                      "evaluated": order, "best": [best.tbl, best.toff, best.hstrt, best.hend, best.tpfd]})
    return {"cases": cases}


# ------------------------------------------------------------------- session
def geometry(setup: dict, motor: dict) -> dict:
    """The box, the motor travel that fits it through the centre and the speed cap, as setup.rs computes them."""
    lo = [setup["axis_minimum"][i] + setup["margin"] for i in range(2)]
    hi = [setup["axis_maximum"][i] - setup["margin"] for i in range(2)]
    if setup.get("area"):
        lo = [max(lo[i], setup["area"]["min"][i]) for i in range(2)]
        hi = [min(hi[i], setup["area"]["max"][i]) for i in range(2)]
    u = motor["u"]
    half = min(min(setup["center"][i] - lo[i], hi[i] - setup["center"][i]) / abs(u[i])
               for i in range(2) if abs(u[i]) > 1e-9)
    un = math.sqrt(u[0] * u[0] + u[1] * u[1] + u[2] * u[2])
    return {"limit": 2.0 * half, "cap": int(math.floor(setup["max_velocity"] / un + 1e-6)),
            "accel": setup["max_accel"] / 10.0}


class FakeKl:
    """What the upstream functions run here ask of Klipper: G-code is recorded, settings are empty (no thermal guard),
    and the command list can't be read (every console channel is tried)."""

    def __init__(self):
        self.scripts = []

    def gcode(self, script):
        self.scripts.append(script)

    def settings(self):
        return {}

    def request(self, *args, **kwargs):
        raise RuntimeError("no Klipper here")


def axis_of(motor: dict) -> str:
    return "x" if motor["u"][0] * motor["u"][1] >= 0 else "y"


class Simulation:
    """Upstream's measurement replaced by the simulated motor: every run in order with its score."""

    def __init__(self, up: Upstream, seed: int):
        self.up = up
        self.rng = random.Random(seed)
        self.runs = []
        self.stage = None
        self.motor = None

    def log(self, stage, registers, speed, direction, cruise, travel, accel, score):
        self.runs.append({"stage": stage, "motor": self.motor, "registers": registers, "speed": speed,
                          "dir": direction, "cruise": cruise, "travel": travel, "accel": accel, "score": score})

    def compact(self) -> list:
        """Each run as a list in RUN_FIELDS' order, registers as [tbl, toff, hstrt, hend, tpfd]."""
        out = []
        for r in self.runs:
            regs = r["registers"]
            regs = None if regs is None else [regs["tbl"], regs["toff"], regs["hstrt"], regs["hend"], regs.get("tpfd")]
            out.append([r["stage"], r["motor"], regs, r["speed"], r["dir"], r.get("cruise", r.get("dwell")),
                        r.get("travel"), r.get("accel"), r["score"]["median"], r["score"].get("p95"),
                        r["score"]["clicks"]])
        return out

    def scan_move(self, hw, ds, args, record, speed, cruise, travel, direction, accel, motion, attempts=2):
        registers = dict(hw.candidate)
        measured = sim.score(self.motor, registers, speed, direction, self.rng)
        record["score"] = dict(measured)
        record["status"] = "ok"
        ds.append(record)
        self.log("scan", registers, speed, direction, cruise, travel, accel,
                 {"median": measured["median_magnitude"], "clicks": measured["clicks"]})
        return record

    def run_measurement(self, hw, ds, args, combo, speed, iteration, direction, travel, accel, motion, attempts=2):
        registers = combo.fields()
        measured = sim.score(self.motor, registers, speed, direction, self.rng)
        record = {"id": self.up.dataset.measurement_id(combo, speed, iteration, direction), "kind": "move",
                  "source": "stream", **registers, "speed": speed, "direction": direction, "iteration": iteration,
                  "status": "ok", "score": dict(measured)}
        ds.append(record)
        self.log(self.stage, registers, speed, direction, args.measure_time, travel, accel,
                 {"median": measured["median_magnitude"], "clicks": measured["clicks"]})
        return record

    def rest(self, dwell: float) -> dict:
        measured = sim.rest_score(self.rng)
        self.runs.append({"stage": "rest", "motor": None, "registers": None, "speed": None, "dir": None,
                          "dwell": dwell, "score": {"median": measured["median_magnitude"],
                                                    "p95": measured["p95_magnitude"], "clicks": 0}})
        return measured


def rounds_json(rounds: dict) -> list:
    return [{"registers": combo.fields(),
             "rounds": [{"iteration": r["iteration"], "magnitudes": r["magnitudes"], "magnitude": r["magnitude"],
                         "clicks": r["clicks"], "score": r["score"]} for r in rows]} for combo, rows in rounds.items()]


def verification(up: Upstream, simulation: Simulation, hw, rest: dict, original, candidate, speeds: list[int],
                 accel: float, limit: float, measure_time: float) -> dict:
    """`verify._plan`'s cruise and `verify._measure`'s rounds, then `verification_report.summarize`."""
    collect = up.collect
    accel = round(accel)
    try:
        cruise = collect.fit_measure_time(speeds, accel, limit, measure_time, keep_limit=True)
    except SystemExit as error:
        return {"error": str(error)}
    records = [{"id": "baseline", "kind": "baseline", "status": "ok",
                "score": {"median_magnitude": rest["median_magnitude"], "p95_magnitude": rest["p95_magnitude"]}}]

    class Args:
        pass
    args = Args()
    args.measure_time = cruise
    simulation.stage = "verify"
    pair = [original, candidate]
    for i, candidate_first in enumerate(up.verification_report.CANDIDATE_FIRST):
        order = pair[::-1] if candidate_first else pair
        for speed in collect.round_order(speeds, i):
            travel = collect.travel_for(speed, accel, args.measure_time)
            for combo in order:
                for direction in (1, -1):
                    simulation.run_measurement(hw, records, args, combo, speed, i, direction, travel, accel, None, 1)
    result = up.verification_report.summarize(records, speeds, original, candidate)
    return {"speeds": speeds, "cruise": cruise, "accel": accel, "original": original.fields(),
            "candidate": candidate.fields(), "result": result}


@contextlib.contextmanager
def measured_by(up: Upstream, simulation: Simulation):
    """Upstream's measurement replaced by the simulated motor, and its back-to-back rounds named as a stage."""
    back_to_back = up.collect.back_to_back

    def final_rounds(*args, **kwargs):
        simulation.stage = "final"
        return back_to_back(*args, **kwargs)
    saved = [(up.find_speed, "measure_move", up.find_speed.measure_move),
             (up.collect, "run_measurement", up.collect.run_measurement),
             (up.collect, "back_to_back", back_to_back)]
    up.find_speed.measure_move = simulation.scan_move
    up.collect.run_measurement = simulation.run_measurement
    up.collect.back_to_back = final_rounds
    try:
        yield
    finally:
        for module, name, value in saved:
            setattr(module, name, value)


def tune_session(up: Upstream, setup: dict, seed: int, workdir: Path) -> dict:
    """Upstream's tune of each motor of the setup in turn, on the simulated motors."""
    simulation = Simulation(up, seed)
    with measured_by(up, simulation):
        return tune_motors(up, setup, simulation, workdir)


def tune_motors(up: Upstream, setup: dict, simulation: Simulation, workdir: Path) -> dict:
    collect, find_speed, peaks, t = up.collect, up.find_speed, up.peaks, up.tmc
    kl = FakeKl()
    screen = collect.Screen(kl, False, popup=False)
    rest = simulation.rest(REST_DWELL)
    tune_args = up.cli.build_parser().parse_args(["tune"])
    seed_root = None
    motors = {}
    for index, motor in enumerate(setup["motors"]):
        simulation.motor = motor["name"]
        axis = axis_of(motor)
        g = geometry(setup, motor)
        driver = t.DRIVERS[motor["driver"][3:]]
        hw = collect.Hardware(kl=kl, stepper="stepper_" + axis, driver=driver, accel_chip=setup["accel_chip"],
                              kinematics="corexy", axis_span=300.0, center=tuple(setup["center"]),
                              max_accel=setup["max_accel"], baseline=dict(motor["registers"]))
        result = {"limit": g["limit"], "cap": g["cap"], "accel": g["accel"]}
        motors[motor["name"]] = result
        # find_speed.scan: the plan, the sweep on the stock registers, and the extension while the curve still rises
        args = up.cli.build_parser().parse_args(["find-speed", "--axis", axis, "--yes"])
        args.source, args.trim = "stream", 0.1
        accel, limit = g["accel"], g["limit"]
        plan = find_speed.build_speed_plan(args, accel, limit)
        ceiling = min(find_speed.fit_max_speed(accel, limit, args.measure_time, args.step), g["cap"])
        root = workdir / ("scan-%d" % index)
        manifest = {"mode": "find-speed", "axis": axis, "stepper": hw.stepper, "driver": driver.name,
                    "iterations": args.iterations, "speeds": [speed for speed, _ in plan]}
        ds = up.dataset.Dataset.create(root, manifest)
        collect.set_rail_fields(kl, hw, driver.default.fields())
        failed = find_speed.run_sweep(hw, ds, args, plan, accel, screen, None, set())
        curve = find_speed.build_curve(ds)
        found = peaks.find_peaks(peaks.smooth([m for _, m in curve]))
        extended = []
        while not failed and curve and not found and find_speed.rising_at_edge(curve, args.max_speed, args.step) \
                and args.max_speed + args.step <= ceiling:
            new_max = min(ceiling, args.max_speed + max(4 * args.step, 40))
            args.min_speed, args.max_speed = args.max_speed + args.step, new_max
            extension = find_speed.build_speed_plan(args, accel, limit)
            extended.append([args.min_speed, args.max_speed])
            manifest["speeds"].extend(speed for speed, _ in extension)
            ds.update_manifest(speeds=manifest["speeds"])
            failed += find_speed.run_sweep(hw, ds, args, extension, accel, screen, None, set())
            curve = find_speed.build_curve(ds)
            found = peaks.find_peaks(peaks.smooth([m for _, m in curve]))
        assert not failed
        recommended = peaks.recommend(curve, found)
        loudest = max(curve, key=lambda point: point[1])[0]
        args.completed_scan = root
        context = up.verify.scan_context(axis, args, recommended)
        result["scan"] = {"speeds": [s for s, _ in curve], "magnitude": [m for _, m in curve],
                          "smoothed": peaks.smooth([m for _, m in curve]), "peaks": [curve[i][0] for i in found],
                          "peak": recommended, "loudest": loudest, "extended": extended,
                          "checkpoints": context.get("checkpoints", []), "incomplete": bool(context.get("incomplete"))}
        if recommended is None:
            result["outcome"] = "no_peak"
            continue
        # collect, as tune.collect_args sets it up: descent at the resonance speed, validation, back-to-back rounds
        search = up.tune.collect_args(tune_args, axis, recommended, str(seed_root) if seed_root else None)
        search.source, search.trim = "stream", 0.1
        space = t.Space.of(search, driver)
        hearing = t.Hearing.of(search)
        speeds = list(search.speed.values())
        try:
            fitted = collect.fit_measure_time(speeds, accel, limit, search.measure_time, keep_limit=False)
        except SystemExit as error:
            result["outcome"] = "no_room"
            result["error"] = str(error)
            continue
        search.measure_time = fitted
        travel = max(collect.travel_for(s, accel, search.measure_time) for s in speeds)
        candidates = up.search.descent_budget(driver, space, hearing=hearing)
        root = workdir / ("tune-%d" % index)
        ds = up.dataset.Dataset.create(root, {
            "axis": axis, "stepper": hw.stepper, "driver": driver.name, "speeds": speeds,
            "iterations": search.iterations, "validate": search.validate, "search": "descent", "accel": accel,
            "measure_time": search.measure_time, "trim": search.trim, "baseline_registers": hw.baseline,
            "motor_settings": {}, **hearing.manifest_fields(), **space.manifest_fields()})
        descent = {}
        original_descent = up.search.multi_start_descent

        def recorded_descent(*a, **k):
            descent["best"] = original_descent(*a, **k)
            return descent["best"]
        up.search.multi_start_descent = recorded_descent
        simulation.stage = "search"
        try:
            collect.run_descent(hw, ds, search, space, speeds, travel, accel, set(), None, screen,
                                estimate=candidates)
        finally:
            up.search.multi_start_descent = original_descent
        simulation.stage = "validate"
        ok, failed, winner, rounds = collect.validate_top(hw, ds, search, speeds, travel, accel, set(), None)
        assert not failed and winner is not None
        collect.report_winner(hw, ds, search, screen, max(10, search.validate), winner, rounds)
        run = ds.manifest()
        seed_root = root
        current = collect.current_registers(hw, t.stock_chopper(driver, True))
        moves = [r for r in simulation.runs if r["motor"] == motor["name"] and r["stage"] == "search"]
        candidates_json = []
        for first, second in zip(moves[0::2], moves[1::2]):
            combo = t.Chopper(**first["registers"])
            magnitudes = [first["score"]["median"], second["score"]["median"]]
            clicks = first["score"]["clicks"] + second["score"]["clicks"]
            candidates_json.append({"registers": first["registers"], "magnitudes": magnitudes, "clicks": clicks,
                                    "score": up.search.penalized_score(combo, magnitudes, driver, hearing,
                                                                       clicks / 2)})
        validated = []
        for r in simulation.runs:
            if r["motor"] == motor["name"] and r["stage"] == "validate" and r["registers"] not in validated:
                validated.append(r["registers"])
        _, why_left_out = collect.block_rivals(hw, search)
        result.update(
            measure_time=search.measure_time, travel=travel, budget=candidates, candidates=candidates_json,
            descent_best=descent["best"].fields(), validated=validated, winner=winner.fields(),
            rounds=rounds_json(rounds), chosen=run["winner"], kept=run["kept"],
            comparison=run["tune_comparison"], current=current.fields(), left_out=why_left_out)
        # tune.run_tune's save, per motor: a winner that differs from the motor's registers, compared back to back,
        # with autosave_reason's checks passed, and at other checkpoints a verification whose outcome is lower
        compared = up.review.compared(run)
        changed = compared and run["winner"] != current.fields()
        reason = up.review.autosave_reason(run["tune_comparison"]) if changed else ""
        result["reason"] = reason
        extra = [p["speed"] for p in result["scan"]["checkpoints"] if p["speed"] != recommended]
        result["verify"] = None
        save = changed and not reason
        if save and extra:
            points = peaks.add_speeds(result["scan"]["checkpoints"], recommended)
            result["verify"] = verification(up, simulation, hw, rest, current, t.Chopper(**run["winner"]),
                                            [p["speed"] for p in points], accel, limit, search.measure_time)
            save = result["verify"].get("result", {}).get("outcome") == "lower"
        result["outcome"] = "saved" if save else "kept"
    return {"setup": setup, "runs": simulation.compact(), "motors": motors, "rest": rest}


def verify_session(up: Upstream, setup: dict, seed: int) -> dict:
    """A verification of saved registers against the previous ones, `verify._measure` per motor."""
    collect, t = up.collect, up.tmc
    simulation = Simulation(up, seed)
    kl = FakeKl()
    rest = simulation.rest(REST_DWELL)
    motors = {}
    for motor in setup["motors"]:
        simulation.motor = motor["name"]
        g = geometry(setup, motor)
        driver = t.DRIVERS[motor["driver"][3:]]
        hw = collect.Hardware(kl=kl, stepper="stepper_" + axis_of(motor), driver=driver, accel_chip="lis2dw",
                              kinematics="corexy", axis_span=300.0, center=tuple(setup["center"]),
                              max_accel=setup["max_accel"], baseline=dict(motor["registers"]))
        speeds = sorted({int(s) for s in motor["speeds"]})
        original = t.baseline_chopper(motor["previous"], default=driver.default)
        candidate = t.baseline_chopper(motor["registers"], default=driver.default)
        motors[motor["name"]] = dict(verification(up, simulation, hw, rest, original, candidate, speeds,
                                                  g["accel"], g["limit"], 1.25), limit=g["limit"])
    return {"setup": setup, "runs": simulation.compact(), "motors": motors, "rest": rest}


def session_reference(up: Upstream) -> dict:
    with tempfile.TemporaryDirectory(prefix="chopper-reference-") as temporary:
        workdir = Path(temporary)
        up.dataset.RESULTS_HOME = workdir / "results"
        plus5 = sim.setup("tune", "20261218-141500")
        voron = sim.setup("tune", "20261218-150000", motors=("quiet", "rising", "flat"), driver="tmc2209",
                          max_accel=7000.0, center=(150.0, 150.0),
                          area={"min": [60.0, 60.0], "max": [240.0, 240.0]},
                          registers={"flat": {"tbl": 1, "toff": 4, "hstrt": 4, "hend": 3}})
        verify = sim.setup("verify", "20261218-160000", motors=("stepper_x", "stepper_y"),
                           registers={"stepper_x": {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 6, "tpfd": 7},
                                      "stepper_y": {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 2, "tpfd": 1}},
                           previous={"stepper_x": dict(sim.STOCK), "stepper_y": dict(sim.STOCK)},
                           speeds={"stepper_x": [64.0, 104.0], "stepper_y": [72.0]})
        with contextlib.redirect_stdout(io.StringIO()):
            sessions = [dict(tune_session(up, plus5, 11, workdir / "plus5"), name="plus5"),
                        dict(tune_session(up, voron, 12, workdir / "voron"), name="voron"),
                        dict(verify_session(up, verify, 13), name="verify")]
    return {"run_fields": RUN_FIELDS, "sessions": sessions}


# ---------------------------------------------------------------------- main
def outputs(up: Upstream) -> dict:
    return {"metrics.json": metrics_reference(up), "peaks.json": peaks_reference(up), "tmc.json": tmc_reference(up),
            "search.json": search_reference(up), "session.json": session_reference(up)}


def text(value) -> str:
    """One line of JSON: the sessions list thousands of runs."""
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("checkout", type=Path, help="chopper-autotune checked out at " + PINNED)
    parser.add_argument("--check", action="store_true", help="compare with the committed files")
    args = parser.parse_args()
    head = subprocess.run(["git", "-C", str(args.checkout), "rev-parse", "HEAD"], capture_output=True, text=True)
    if head.returncode != 0 or head.stdout.strip() != PINNED:
        raise SystemExit(f"{args.checkout} isn't chopper-autotune at {PINNED}")
    up = Upstream(args.checkout.resolve())
    files = {name: text(value) for name, value in outputs(up).items()}
    if args.check:
        stale = [name for name, content in files.items()
                 if not (TESTDATA / name).exists() or (TESTDATA / name).read_text() != content]
        if stale:
            print("stale: " + ", ".join(stale))
            return 1
        print("testdata matches upstream")
        return 0
    TESTDATA.mkdir(parents=True, exist_ok=True)
    for name, content in files.items():
        (TESTDATA / name).write_text(content)
    print("wrote " + ", ".join(sorted(files)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
