#!/usr/bin/env python3
"""A simulated printer for `vo-services chopper-tuning`: it answers every run the program asks for with a capture.

Each simulated motor has a vibration surface over its chopper registers and its speed. Its resonances are peaks over
speed, and the registers scale how much the motor excites them, with a valley away from the stock registers. Every
measurement carries seeded noise, the reverse direction runs a little louder, and registers with a high hysteresis
click now and then. `score` gives a measurement's median magnitude and clicks, which scripts/chopper_tuning_reference.py
feeds to upstream's own code. `SimulatedPrinter.capture` samples the same surface as an accelerometer would, for the
program itself.

Used by installer/tests/interface/test_chopper_tuning.py, and on its own to write a whole tuning's and verification's
reports and progress for the Valve Oil UI's fixtures:

    cargo build --manifest-path rust/Cargo.toml -p vo-services
    python3 scripts/chopper_tuning_simulate.py --out <folder> [--binary rust/target/debug/vo-services]
"""
from __future__ import annotations

import argparse
import json
import math
import os
import random
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Callable

REPO_ROOT = Path(__file__).resolve().parents[1]
RESULTS = "/home/qidi/printer_data/config/vo_chopper_tuning"
SESSIONS = "/home/qidi/.cache/valve-oil/chopper-tuning"
FS = 1600.0
STOCK = {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 2, "tpfd": 4}
FINGERPRINT = {"driver": "tmc2240", "run_current": 1.07, "microsteps": 32, "interpolate": True, "slope_control": 2,
               "chm": 0, "rotation_distance": 39.0}

# Each motor: its toolhead direction, its resonances (speed mm/s, half width mm/s, height mm/s²), the vibration away
# from them and how it changes with speed, the registers it is quietest on, and how much the registers change its
# vibration (`gain`, 0 for a motor the registers don't change).
MOTORS = {
    "stepper_x": {"u": [0.5, 0.5, 0.0], "floor": 220.0, "slope": 0.002,
                  "peaks": [[64.0, 6.0, 1800.0], [104.0, 5.0, 900.0]],
                  "best": {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 6, "tpfd": 7}, "gain": 1.0},
    "stepper_y": {"u": [0.5, -0.5, 0.0], "floor": 240.0, "slope": 0.002, "peaks": [[72.0, 7.0, 1600.0]],
                  "best": {"tbl": 2, "toff": 5, "hstrt": 2, "hend": 8, "tpfd": 2}, "gain": 1.0},
    # flat: the registers barely matter, so no candidate is lower in every round
    "flat": {"u": [0.5, 0.5, 0.0], "floor": 220.0, "slope": 0.002, "peaks": [[58.0, 6.0, 1500.0]],
             "best": {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 2, "tpfd": 4}, "gain": 0.0},
    # rising: the resonance sits above the default scan's 120 mm/s, so the scan extends
    "rising": {"u": [0.5, 0.5, 0.0], "floor": 200.0, "slope": 0.002, "peaks": [[136.0, 8.0, 1700.0]],
               "best": {"tbl": 1, "toff": 5, "hstrt": 4, "hend": 5, "tpfd": 6}, "gain": 1.0},
    # quiet: no resonance, and quieter the faster it runs
    "quiet": {"u": [0.5, -0.5, 0.0], "floor": 260.0, "slope": -0.004, "peaks": [], "best": STOCK, "gain": 0.0},
}
REST_MEDIAN = 38.0
REST_P95 = 85.0
NOISE = 0.015


def register_factor(motor: str, registers: dict) -> float:
    """How strongly the registers excite the motor's resonances: 0.6 on its best registers, more away from them."""
    spec = MOTORS[motor]
    best = spec["best"]
    d = {name: registers.get(name, best.get(name, 0)) - best.get(name, 0) for name in best}
    bowl = (0.05 * d["toff"] ** 2 + 0.012 * d["hstrt"] ** 2 + 0.004 * d["hend"] ** 2 + 0.04 * d["tbl"] ** 2
            + 0.002 * d.get("tpfd", 0) ** 2 + 0.006 * d["toff"] * d["hend"])
    return 0.6 + spec["gain"] * min(bowl, 1.5) + (1.0 - spec["gain"]) * 0.2


def expected(motor: str, registers: dict, speed: float, direction: int) -> float:
    """The motor's median vibration magnitude without noise, mm/s²."""
    spec = MOTORS[motor]
    resonance = sum(height / (1.0 + ((speed - at) / width) ** 2) for at, width, height in spec["peaks"])
    value = spec["floor"] * (1.0 + spec["slope"] * speed) + resonance * register_factor(motor, registers)
    return value * (1.02 if direction < 0 else 1.0)


def clicky(registers: dict) -> bool:
    """A high hysteresis clicks: (HSTRT+1) + (HEND-3) of 13 or more."""
    return registers["hstrt"] + 1 + registers["hend"] - 3 >= 13


def score(motor: str, registers: dict, speed: float, direction: int, rng: random.Random) -> dict:
    """One measurement: the median magnitude with noise, and its clicks."""
    noise = rng.gauss(0.0, 1.0)
    click = rng.random()
    median = expected(motor, registers, speed, direction) * (1.0 + NOISE * noise)
    clicks = 1 if clicky(registers) and click < 0.5 else 0
    return {"median_magnitude": median, "clicks": clicks}


def rest_score(rng: random.Random) -> dict:
    return {"median_magnitude": REST_MEDIAN * (1.0 + 0.02 * rng.gauss(0.0, 1.0)),
            "p95_magnitude": REST_P95 * (1.0 + 0.02 * rng.gauss(0.0, 1.0))}


def setup(mode: str, session: str, *, motors=("stepper_x", "stepper_y"), registers=None, previous=None,
          speeds=None, center=(162.0, 162.0), driver: str = "tmc2240", max_accel: float = 20000.0,
          area=None) -> dict:
    """A Plus 5-like setup.json. `registers`, `previous` and `speeds` are per motor name."""
    stock = dict(STOCK) if driver in ("tmc2240", "tmc5160") else {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 0}
    return {
        "format": "vo-chopper-tuning-setup", "version": 1, "mode": mode, "session": session,
        "results_dir": RESULTS,
        "motors": [{"name": n, "u": MOTORS[n]["u"], "driver": driver,
                    "registers": dict((registers or {}).get(n, stock)), "stock": dict(stock),
                    "previous": (previous or {}).get(n), "speeds": (speeds or {}).get(n),
                    "fingerprint": dict(FINGERPRINT, driver=driver)} for n in motors],
        "max_velocity": 500.0, "max_accel": max_accel, "accel_chip": "lis2dw", "accel_rate": FS,
        "center": list(center), "axis_minimum": [0.0, 0.0], "axis_maximum": [326.0, 325.0],
        "area": area if area is not None else {"min": [10.0, 10.0], "max": [316.0, 310.0]}, "margin": 10.0,
        "meta": {"software": "simulated", "kinematics": "corexy", "printer": "simulated Plus 5"}}


class SimulatedPrinter:
    """Makes the capture of each run action from the motors' surfaces."""

    def __init__(self, seed: int = 1):
        self.random = random.Random(seed)
        self.clock = 100.0

    def capture(self, action: dict, *, end: bool = True, params: dict | None = None,
                registers: dict | None = None) -> bytes:
        rng = self.random
        pre, post = action["settle"][1], action["settle"][2]
        start = self.clock + pre
        if action["kind"] == "rest":
            duration = action["dwell"]
            level, clicks = REST_MEDIAN, 0
        else:
            v, a = action["speed"], action["accel"]
            length = math.dist(action["start"], action["end"])
            duration = length / action["toolhead_speed"] + action["toolhead_speed"] / a
            measured = score(action["motor"], action["registers"], v, action["dir"], rng)
            level, clicks = measured["median_magnitude"], measured["clicks"]
        t_end = start + duration
        stop = t_end + post
        header = {"format": "vo-chopper-tuning-capture", "version": 1, "tool": "chopper_tuning",
                  "created": "2026-12-18T14:15:00", "params": dict({
                      "run": action["run"], "motor": action["motor"], "speed": action["speed"],
                      "dir": action["dir"], "stage": action["stage"], "kind": action["kind"],
                      "move": [start, t_end], "registers": registers or action["registers"],
                      "driver": {"temperature": 41.0, "flags": []}}, **(params or {}))}
        out = bytearray(json.dumps(header, separators=(",", ":")).encode() + b"\n")
        n = int((stop - self.clock) * FS)
        click_at = int((start + 0.02 - self.clock) * FS)
        gauss = rng.gauss
        phase = rng.random() * 2.0 * math.pi
        for first in range(0, n, 160):
            count = min(160, n - first)
            out += json.dumps({"m": "run", "n": count}, separators=(",", ":")).encode() + b"\n"
            for i in range(first, first + count):
                t = self.clock + i / FS
                moving = start <= t <= t_end
                m = (level if moving else REST_MEDIAN) * (1.0 + 0.02 * gauss(0.0, 1.0))
                theta = phase + 2.0 * math.pi * 137.0 * t
                x, y = m * math.cos(theta), m * math.sin(theta)
                if moving and clicks and click_at <= i < click_at + 1:
                    x += 40.0 * level
                out += struct.pack("<4d", t, x, y, 9810.0 + 0.05 * m * gauss(0.0, 1.0))
        if end:
            out += b'{"end":true}\n'
        self.clock = stop + 0.3
        return bytes(out)


def drive(run: Callable[[list[str]], dict], root: Path, session_dir: str, printer: SimulatedPrinter,
          on_action: Callable[[dict], None] | None = None, limit: int = 5000) -> list[dict]:
    """Runs a session whose setup.json is written: start, then a capture and next for every run action."""
    actions = [run(["start", session_dir])]
    while actions[-1]["action"] == "run" and len(actions) <= limit:
        if on_action:
            on_action(actions[-1])
        capture = f"{session_dir}/run-{actions[-1]['run']}.vost"
        (root / capture.lstrip("/")).write_bytes(printer.capture(actions[-1]))
        actions.append(run(["next", session_dir, capture]))
    return actions


def runner(binary: Path, root: Path) -> Callable[[list[str]], dict]:
    env = dict(os.environ, VO_SERVICES_TEST_ROOT=str(root))

    def run(args: list[str]) -> dict:
        result = subprocess.run([str(binary), "chopper-tuning", *args], env=env, capture_output=True, text=True,
                                timeout=120)
        if result.returncode != 0:
            raise SystemExit(f"chopper-tuning {args[0]} exited {result.returncode}: {result.stderr.strip()}")
        return json.loads(result.stdout.splitlines()[-1])
    return run


def write_setup(root: Path, session_dir: str, value: dict) -> None:
    path = root / session_dir.lstrip("/")
    path.mkdir(parents=True, exist_ok=True)
    (path / "setup.json").write_text(json.dumps(value))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--binary", type=Path, default=REPO_ROOT / "rust/target/debug/vo-services")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="vo-chopper-tuning-") as temporary:
        root = Path(temporary)
        run = runner(args.binary, root)
        results = root / RESULTS.lstrip("/")
        snapshots = {}

        def snapshot(name):
            def take(action):
                done, total = action["progress"]["done"], action["progress"]["total"]
                if name not in snapshots and total and done >= total // 2:
                    snapshots[name] = (results / "progress.json").read_text()
            return take

        printer = SimulatedPrinter(seed=7)
        tune = "20261218-141500"
        session = f"{SESSIONS}/{tune}"
        write_setup(root, session, setup("tune", tune))
        actions = drive(run, root, session, printer, snapshot("tune"))
        done = actions[-1]
        if done["action"] != "done":
            raise SystemExit(f"The tuning ended with {done}")
        print("\n".join(done["summary"]))
        saved = done["save"] or {}
        verify = "20261218-145500"
        session = f"{SESSIONS}/{verify}"
        report = json.loads((results / f"tune-{tune}.json").read_text())
        motors = [name for name in ("stepper_x", "stepper_y") if name in saved]
        if motors:
            speeds = {name: [report["motors"][name]["scan"]["peak"]]
                      + [p["speed"] for p in report["motors"][name]["scan"]["checkpoints"]
                         if p["speed"] != report["motors"][name]["scan"]["peak"]] for name in motors}
            write_setup(root, session, setup("verify", verify, motors=motors, registers=saved,
                                             previous={name: STOCK for name in motors}, speeds=speeds))
            actions = drive(run, root, session, printer, snapshot("verify"))
            if actions[-1]["action"] != "done":
                raise SystemExit(f"The verification ended with {actions[-1]}")
            print("\n".join(actions[-1]["summary"]))
        args.out.mkdir(parents=True, exist_ok=True)
        for path in results.glob("*-*.json"):
            shutil.copy(path, args.out / f"simulated-{path.name}")
        for name, text in snapshots.items():
            (args.out / f"simulated-progress-{name}.json").write_text(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
