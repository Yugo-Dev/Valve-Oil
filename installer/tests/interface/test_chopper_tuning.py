"""`vo-services chopper-tuning start|next` plans and scores Valve Oil's chopper tuning runs for its Klipper module
(openspec/changes/archive/2026-12-18-add-chopper-tuning). These drive whole sessions as the module does, answering
every run with a capture from scripts/chopper_tuning_simulate.py's simulated printer, and read the actions, the
reports and progress.json (rust/vo-services/src/chopper_tuning/README.md)."""
from __future__ import annotations

import json
import math

from installer.tests.interface.harness import Printer, Service, for_each_implementation
from scripts import chopper_tuning_simulate as sim

RESULTS = sim.RESULTS
TUNE = f"{sim.SESSIONS}/20261218-141500"
VERIFY = f"{sim.SESSIONS}/20261218-145500"
STAGES = ("rest", "scan", "search", "validate", "final", "verify")


class ChopperTuning:
    implementation = None

    def setUp(self) -> None:
        self.printer = Printer()
        self.addCleanup(self.printer.remove)
        self.simulated = sim.SimulatedPrinter(seed=3)

    def call(self, *args: str):
        return Service(self.implementation, self.printer, *args).run(timeout=60)

    def action(self, *args: str) -> dict:
        result = self.call(*args)
        self.assertEqual(result.returncode, 0, result.stdout)
        lines = result.stdout.strip().splitlines()
        self.assertEqual(len(lines), 1, result.stdout)
        return json.loads(lines[0])

    def write_setup(self, session: str, value: dict) -> None:
        self.printer.write(f"{session}/setup.json", json.dumps(value))

    def drive(self, session: str, on_action=None) -> list[dict]:
        return sim.drive(lambda args: self.action(*args), self.printer.root, session, self.simulated, on_action)

    def answer(self, session: str, action: dict, **changes) -> dict:
        capture = f"{session}/run-{action['run']}.vost"
        self.printer.path(capture).write_bytes(self.simulated.capture(action, **changes))
        return self.action("next", session, capture)

    def assert_inside_the_area(self, action: dict) -> None:
        for x, y in (action["start"], action["end"]):
            self.assertTrue(10.0 <= x <= 316.0 and 10.0 <= y <= 310.0, action)

    def test_a_tune_finds_the_resonance_and_saves_registers_that_pass_the_gate(self) -> None:
        progress_seen = []
        self.write_setup(TUNE, sim.setup("tune", "20261218-141500", motors=("stepper_x",)))
        actions = self.drive(TUNE, lambda a: progress_seen.append(a["progress"]))
        done = actions[-1]
        self.assertEqual(done["action"], "done", done)
        runs = actions[:-1]
        self.assertEqual([a["run"] for a in runs], list(range(1, len(runs) + 1)))
        # the rest first, then each stage in order
        self.assertEqual((runs[0]["kind"], runs[0]["stage"], runs[0]["dwell"]), ("rest", "rest", 1.25))
        self.assertEqual(runs[0]["start"], runs[0]["end"])
        stages = [STAGES.index(a["stage"]) for a in runs]
        self.assertEqual(stages, sorted(stages))
        self.assertEqual({a["stage"] for a in runs}, set(STAGES))
        for a in runs[1:]:
            self.assertEqual((a["kind"], a["motor"], a["dwell"]), ("stroke", "stepper_x", None))
            self.assert_inside_the_area(a)
            # the stroke runs along the motor's toolhead direction, |u| = 0.707
            self.assertAlmostEqual(a["toolhead_speed"], a["speed"] * math.sqrt(0.5), places=9)
            dx, dy = a["end"][0] - a["start"][0], a["end"][1] - a["start"][1]
            self.assertAlmostEqual(dx, dy * 1.0, places=9)
            self.assertEqual(dx > 0, a["dir"] == 1)
            self.assertEqual(set(a["registers"]), {"tbl", "toff", "hstrt", "hend", "tpfd"})
            if a["stage"] == "scan":
                self.assertEqual(a["registers"], sim.STOCK)
            elif a["stage"] in ("search", "validate", "final"):
                self.assertEqual(a["speed"], 64.0)
        scan = [a["speed"] for a in runs if a["stage"] == "scan"]
        self.assertEqual(scan, [float(s) for s in range(20, 121, 2) for _ in (1, -1)])
        self.assertEqual({a["speed"] for a in runs if a["stage"] == "verify"}, {64.0, 104.0})
        for i, progress in enumerate(progress_seen):
            self.assertEqual(progress["done"], i)
            self.assertGreater(progress["total"], progress["done"])
        messages = [m for a in actions for m in a["messages"]]
        self.assertIn("stepper_x resonates at 64 mm/s.", messages)
        self.assertEqual(done["report"], f"{RESULTS}/tune-20261218-141500.json")
        self.assertEqual(list(done["save"]), ["stepper_x"])
        self.assertEqual(done["kept"], [])
        self.assertTrue(done["summary"][0].startswith("stepper_x saved "), done["summary"])
        report = json.loads(self.printer.read(f"{RESULTS}/tune-20261218-141500.json"))
        self.assertEqual((report["format"], report["version"]), ("vo-chopper-tuning-tune", 1))
        motor = report["motors"]["stepper_x"]
        self.assertEqual((motor["outcome"], motor["why"], motor["after"]), ("saved", None, done["save"]["stepper_x"]))
        self.assertEqual(motor["before"], sim.STOCK)
        self.assertEqual(motor["scan"]["peak"], 64.0)
        self.assertEqual([p["speed"] for p in motor["scan"]["checkpoints"]], [64, 104])
        self.assertEqual(motor["final"]["lower"], {"fwd": 4, "rev": 4})
        self.assertGreater(motor["final"]["ratio"], 1.1)
        self.assertEqual(motor["verify"]["verdict"], "lower")
        self.assertEqual(len([a for a in runs if a["stage"] == "search"]), 2 * len(motor["candidates"]))
        self.assertEqual(motor["fingerprint"]["driver"], "tmc2240")
        self.assertGreater(report["rest"]["p95"], report["rest"]["median"])
        progress = json.loads(self.printer.read(f"{RESULTS}/progress.json"))
        self.assertEqual((progress["ended"], progress["current"]), ("done", None))
        self.assertEqual((progress["done"], progress["total"]), (len(runs), len(runs)))
        self.assertEqual(progress["scan"]["stepper_x"]["checkpoints"], [104.0])
        self.assertEqual(self.action("next", TUNE, f"{TUNE}/run-1.vost")["message"], "The session has ended.")

    def test_a_verification_compares_the_saved_registers_with_the_previous_ones(self) -> None:
        best = {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 6, "tpfd": 7}
        self.write_setup(VERIFY, sim.setup("verify", "20261218-145500", motors=("stepper_x",),
                                           registers={"stepper_x": best}, previous={"stepper_x": sim.STOCK},
                                           speeds={"stepper_x": [104.0, 64.0]}))
        actions = self.drive(VERIFY)
        done = actions[-1]
        self.assertEqual(done["action"], "done", done)
        runs = actions[:-1]
        self.assertEqual(len(runs), 1 + 2 * 4 * 2 * 2)
        strokes = runs[1:]
        self.assertTrue(all(a["stage"] == "verify" for a in strokes))
        # each set goes first twice, and the speeds reverse every other round
        firsts = [strokes[k]["registers"] == best for k in range(0, 32, 8)]
        self.assertEqual(firsts, [False, True, True, False])
        self.assertEqual([strokes[k]["speed"] for k in range(0, 32, 8)], [64.0, 104.0, 64.0, 104.0])
        self.assertEqual((done["save"], done["kept"]), (None, ["stepper_x"]))
        report = json.loads(self.printer.read(f"{RESULTS}/verify-20261218-145500.json"))
        self.assertEqual(report["format"], "vo-chopper-tuning-verify")
        motor = report["motors"]["stepper_x"]
        self.assertEqual((motor["verdict"], motor["registers"], motor["previous"]), ("lower", best, sim.STOCK))
        self.assertEqual([(p["speed"], p["dir"]) for p in motor["points"]], [(64.0, 1), (64.0, -1), (104.0, 1),
                                                                          (104.0, -1)])
        for point in motor["points"]:
            self.assertEqual(point["trend"], "lower")
            self.assertLess(point["registers"], point["previous"])
            self.assertEqual(len(point["rounds"]), 4)

    def test_a_motor_without_a_resonance_keeps_its_registers_after_the_scan(self) -> None:
        self.write_setup(TUNE, sim.setup("tune", "20261218-141500", motors=("quiet",), driver="tmc2209"))
        actions = self.drive(TUNE)
        done = actions[-1]
        self.assertEqual(done["action"], "done", done)
        self.assertEqual({a["stage"] for a in actions[1:-1]}, {"scan"})
        self.assertTrue(all("tpfd" not in a["registers"] for a in actions[1:-1]))
        self.assertEqual((done["save"], done["kept"]), (None, ["quiet"]))
        motor = json.loads(self.printer.read(f"{RESULTS}/tune-20261218-141500.json"))["motors"]["quiet"]
        self.assertEqual((motor["outcome"], motor["scan"]["peak"]), ("no_peak", None))
        self.assertIn("No clear resonance peak", motor["why"])

    def test_a_failed_measurement_runs_again_once(self) -> None:
        self.write_setup(TUNE, sim.setup("tune", "20261218-141500", motors=("stepper_x",)))
        rest = self.action("start", TUNE)
        first = self.answer(TUNE, rest)
        self.assertEqual((first["run"], first["stage"]), (2, "scan"))
        wrong = dict(sim.STOCK, toff=5)
        again = self.answer(TUNE, first, registers=wrong)
        self.assertEqual(again["action"], "run")
        self.assertEqual(again["run"], 3)
        for key in ("stage", "speed", "dir", "registers", "start", "end"):
            self.assertEqual(again[key], first[key])
        self.assertTrue(any("failed" in m and "read back" in m for m in again["messages"]), again["messages"])
        failed = self.answer(TUNE, again, registers=wrong)
        self.assertEqual(failed["action"], "fail")
        self.assertIn("failed twice", failed["message"])
        self.assertFalse(any(p.name.startswith("tune-") for p in self.printer.path(RESULTS).iterdir()))
        progress = json.loads(self.printer.read(f"{RESULTS}/progress.json"))
        self.assertEqual(progress["ended"], "fail")

    def test_an_incomplete_capture_ends_the_session(self) -> None:
        self.write_setup(TUNE, sim.setup("tune", "20261218-141500", motors=("stepper_x",)))
        first = self.action("start", TUNE)
        self.assertEqual(first["action"], "run")
        capture = f"{TUNE}/run-1.vost"
        self.printer.path(capture).write_bytes(self.simulated.capture(first, end=False))
        failed = self.action("next", TUNE, capture)
        self.assertEqual(failed["action"], "fail")
        self.assertIn("incomplete", failed["message"])
        self.assertFalse(self.printer.path(capture).exists())
        self.assertEqual(self.action("next", TUNE, capture)["message"], "The session has ended.")

    def test_a_capture_of_another_run_or_a_hot_driver_ends_the_session(self) -> None:
        for params, words in (({"run": 7}, "isn't run 1"), ({"stage": "scan"}, "isn't run 1"),
                              ({"driver": {"temperature": 41.0, "flags": ["otpw"]}}, "overheating (otpw)"),
                              ({"driver": {"temperature": 104.0, "flags": []}}, "overheating (104 °C)")):
            with self.subTest(params=params):
                self.printer.path(f"{TUNE}/state.json").unlink(missing_ok=True)
                self.write_setup(TUNE, sim.setup("tune", "20261218-141500", motors=("stepper_x",)))
                first = self.action("start", TUNE)
                failed = self.answer(TUNE, first, params=params)
                self.assertEqual(failed["action"], "fail")
                self.assertIn(words, failed["message"])

    def test_a_bad_setup_is_refused_before_any_run(self) -> None:
        cases = (
            ({"mode": "trim"}, "mode"),
            ({"accel_rate": None}, "accel_rate"),
            ({"center": [5.0, 162.0]}, "calibration centre X"),
            ({"area": {"min": [161.0, 161.0], "max": [163.0, 163.0]}}, "No scan speed of stepper_x fits"),
            ({"results_dir": "relative/dir"}, "results_dir"),
        )
        for change, words in cases:
            with self.subTest(change=change):
                value = sim.setup("tune", "20261218-141500", motors=("stepper_x",))
                value.update(change)
                self.write_setup(TUNE, value)
                self.printer.path(f"{TUNE}/state.json").unlink(missing_ok=True)
                failed = self.action("start", TUNE)
                self.assertEqual(failed["action"], "fail")
                self.assertIn(words, failed["message"])
                self.assertEqual(self.action("next", TUNE, f"{TUNE}/run-1.vost")["message"], "The session has ended.")
        value = sim.setup("tune", "20261218-141500", motors=("stepper_x",))
        value["motors"][0]["driver"] = "tmc2100"
        self.write_setup(TUNE, value)
        self.assertIn("isn't a TMC driver", self.action("start", TUNE)["message"])
        value = sim.setup("tune", "20261218-141500", motors=("stepper_x",))
        value["motors"][0]["registers"]["toff"] = 0
        self.write_setup(TUNE, value)
        self.assertIn("registers of stepper_x aren't valid", self.action("start", TUNE)["message"])
        self.printer.write(f"{TUNE}/setup.json", "not json")
        self.assertIn("isn't JSON", self.action("start", TUNE)["message"])
        value = sim.setup("verify", "20261218-145500", motors=("stepper_x",), previous={"stepper_x": sim.STOCK},
                          speeds={"stepper_x": [64.0]})
        self.write_setup(VERIFY, value)
        self.assertIn("previous ones", self.action("start", VERIFY)["message"])

    def test_the_command_line(self) -> None:
        result = self.call("start")
        self.assertEqual(result.returncode, 2)
        self.assertIn("usage:", result.stdout)
        result = self.call("start", "/home/qidi/nowhere")
        self.assertEqual(result.returncode, 1)
        self.assertIn("doesn't exist", result.stdout)
        self.printer.write(f"{TUNE}/state.json", "{}")
        result = self.call("next", TUNE, f"{TUNE}/run-1.vost")
        self.assertEqual(result.returncode, 1)
        self.assertIn("state isn't readable", result.stdout)


for_each_implementation("chopper-tuning", globals(), ChopperTuning)
