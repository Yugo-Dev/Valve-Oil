"""vo_chopper_tuning homes X and Y on the stock chopper registers, as batch-mode driver writes and step streams.

test_chopper_tuning.py runs the module against fakes of Klipper's TMC objects. These tests run it in this tree's Klipper
in batch mode (`klippy.py -o`) on the Plus 5's and Q2's X/Y steppers and TMC2240 drivers from QIDI's stock printer.cfg,
with tuned registers saved for both drivers, and log each CHOPCONF write with the earliest clock it goes out at
(fixtures/chopper_tuning/vo_test_chopper_tuning_homing.py). For each homing move, including one that ends without a
trigger:
- both CoreXY drivers are on the stock registers before the move's first step, written after the steps queued before
  the home, each in one CHOPCONF write
- nothing changes them during the move
- each gets its tuned registers back in one write after the move's last step, and before a failed home's error is
  reported
- no write switches a driver off (TOFF 0)
Batch mode needs Linux, a C compiler, cffi and greenlet, as on the printers."""
from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from installer.tests.helpers import FIXTURES_ROOT, REPO_ROOT
from installer.tests.klipper import test_phase_shift_steps as steps_test

PROBE = FIXTURES_ROOT / "chopper_tuning/vo_test_chopper_tuning_homing.py"
EXTRAS = REPO_ROOT / "installer/klipper/extras"
STOCK = {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 2, "tpfd": 4}
TUNED = {"stepper_x": {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 2, "tpfd": 4},
         "stepper_y": {"tbl": 3, "toff": 5, "hstrt": 4, "hend": 1, "tpfd": 2}}
SECTIONS = ("printer", "stepper_x", "stepper_y", "tmc2240 stepper_x", "tmc2240 stepper_y")
COMMANDS = ["config_spi oid=%c pin=%u cs_active_high=%c",
            "spi_set_software_bus oid=%c miso_pin=%u mosi_pin=%u sclk_pin=%u mode=%u rate=%u",
            "spi_send oid=%c data=%*s", "spi_transfer oid=%c data=%*s"]
RESPONSES = ["spi_transfer_response oid=%c response=%*s"]
# A Z axis on pins neither printer's X/Y use, which CoreXY kinematics needs, and SET_KINEMATIC_POSITION.
OTHER = """
[stepper_z]
step_pin: PB0
dir_pin: PB1
enable_pin: !PB2
microsteps: 16
rotation_distance: 4
endstop_pin: PB6
position_endstop: 0
position_max: 250

[force_move]
enable_force_move: True

[vo_chopper_tuning]
analyzer: /bin/false
session_folder: {root}/sessions

[vo_test_chopper_tuning_homing]
"""
# A move, then X and Y homes with moves between them, and a home of X that ends without a trigger. Batch mode exits at
# that home's error, so a dwell before it keeps the steps before it in the output.
GCODE = """
SET_KINEMATIC_POSITION X=150 Y=150 Z=10
G90
G1 X100 Y120 F6000
G28 X
G1 X150 Y150 F6000
G28 Y
G1 X120 Y100 F6000
G4 P3000
M400
TEST_FAIL_NEXT_HOME
G28 X
"""


def stock_config(printer_id: str) -> str:
    """The X/Y sections of QIDI's newest stock printer.cfg for the printer, with tuned registers saved for both."""
    firmware = sorted((REPO_ROOT / f"installer/stock/qidi-{printer_id}-defaults/firmwares").iterdir())[-1]
    text = (firmware / "config/printer.cfg").read_text(encoding="utf-8")
    out = []
    for name in SECTIONS:
        body = re.search(r"^\[%s\]\n(.*?)(?=^\[)" % re.escape(name), text, re.M | re.S).group(1)
        lines = [line.split("#", 1)[0].rstrip() for line in body.splitlines()]
        if name.startswith("tmc2240 "):
            lines += ["driver_%s: %d" % (field.upper(), value) for field, value in TUNED[name.split()[1]].items()]
        out.append("[%s]\n%s\n" % (name, "\n".join(line for line in lines if line)))
    return "[mcu]\nserial: /dev/null\n\n" + "\n".join(out)


def make_dictionary() -> dict:
    mcu_dict = steps_test.make_dictionary()
    for fmt in COMMANDS:
        mcu_dict["commands"][fmt] = len(mcu_dict["commands"]) + 10
    for fmt in RESPONSES:
        mcu_dict["responses"][fmt] = len(mcu_dict["responses"]) + 80
    return mcu_dict


class Tree(steps_test.Tree):
    """test_phase_shift_steps.py's test copy of klipper/klippy, with vo_chopper_tuning, its shared recorder and the
    probe, and an MCU that has SPI."""

    def __init__(self, root: Path):
        super().__init__(root)
        extras = root / "klippy/extras"
        shutil.copy(EXTRAS / "chopper_tuning.py", extras / "vo_chopper_tuning.py")
        shutil.copy(EXTRAS / "accel_capture.py", extras / "vo_accel_capture.py")
        shutil.copy(PROBE, extras / PROBE.name)
        (root / "mcu.dict").write_text(json.dumps(make_dictionary()))

    def configure(self, printer_id: str) -> None:
        (self.root / "printer.cfg").write_text(stock_config(printer_id) + OTHER.format(root=self.root))

    def run(self, text: str) -> tuple[dict, str, str]:
        """As test_phase_shift_steps.py's, for G-code that ends with a failed home. Batch mode exits at a G-code error,
        so the failed home is the last command and its exit status is let through."""
        self.runs += 1
        name = f"run{self.runs}"
        (self.root / f"{name}.gcode").write_text(text)
        serial, log = self.root / f"{name}.serial", self.root / f"{name}.log"
        for _ in range(5):
            log.unlink(missing_ok=True)
            result = subprocess.run([sys.executable, "klippy/klippy.py", "printer.cfg", "-i", f"{name}.gcode",
                                     "-o", str(serial), "-d", "mcu.dict", "-l", str(log)],
                                    cwd=self.root, capture_output=True, text=True, timeout=600)
            log_text = log.read_text() if log.exists() else ""
            failed_home = "No trigger on stepper_x after full movement" in log_text
            if (result.returncode and not failed_home) or re.search(
                    r"Invalid sequence|stepcompress o=|Internal error|Traceback", log_text):
                raise AssertionError(
                    f"klippy failed ({result.returncode}):\n{result.stderr[-3000:]}\n{log_text[-5000:]}")
            dump = subprocess.run([sys.executable, "klippy/parsedump.py", "mcu.dict", str(serial)], cwd=self.root,
                                  capture_output=True, text=True, check=True).stdout
            # The motor-off commands sent at exit come after the last steps, and the drivers' reads after them.
            lines = dump.splitlines()
            last_step = max(i for i, line in enumerate(lines) if line.startswith("queue_step"))
            if any(line.startswith("queue_digital_out") for line in lines[last_step:]):
                return steps_test.decode_steps(dump), dump, log_text
        raise AssertionError(f"{name}'s output was cut short five times")


def probe_log(log: str) -> list:
    """The probe's lines and the G-code errors, in order."""
    out = []
    for line in log.splitlines():
        m = re.search(r"vo_test_chopper_tuning_homing (\{.*\})", line)
        if m:
            out.append(json.loads(m.group(1)))
        elif "No trigger on" in line:
            out.append({"kind": "error text", "line": line})
    return out


@unittest.skipUnless(steps_test.CAN_RUN, steps_test.WHY_NOT)
class ChopperTuningHomingTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.tmp = tempfile.TemporaryDirectory()
        cls.tree = Tree(Path(cls.tmp.name))

    @classmethod
    def tearDownClass(cls) -> None:
        cls.tmp.cleanup()

    def test_x_and_y_home_on_the_stock_registers_and_get_the_tuned_ones_back(self) -> None:
        for printer_id, pins in (("plus5", {"stepper_x": "PC14", "stepper_y": "PB4"}),
                                 ("q2", {"stepper_x": "PB4", "stepper_y": "PC14"})):
            with self.subTest(printer=printer_id):
                self.tree.configure(printer_id)
                steps, _, log = self.tree.run(GCODE)
                events = probe_log(log)
                # Writes once Klipper runs; the ones before are the drivers' setup from printer.cfg.
                ready = next(i for i, e in enumerate(events) if e["kind"] == "ready")
                writes = [(i, e) for i, e in enumerate(events) if e["kind"] == "write" and i > ready]
                starts = [(i, e) for i, e in enumerate(events) if e["kind"] == "home start"]
                ends = [(i, e) for i, e in enumerate(events) if e["kind"] == "home end"]
                self.assertEqual(len(starts), 3, events)
                self.assertEqual(len(ends), 3)
                self.assertEqual([e["failed"] for _, e in ends], [False, False, True])
                for _, start in starts:
                    # Each home's endstop drives both CoreXY motors.
                    self.assertEqual(start["steppers"], ["stepper_x", "stepper_y"])
                for name in ("stepper_x", "stepper_y"):
                    mine = [(i, e) for i, e in writes if e["stepper"] == name]
                    self.assertFalse([e for _, e in mine if e["registers"]["toff"] == 0])
                    bounds = [i for i, _ in starts[1:]] + [len(events)]
                    for (si, start), (ei, end), next_start in zip(starts, ends, bounds):
                        clocks = [c for c, _ in steps[pins[name]]]
                        home_steps = [c for c in clocks if start["clock"] <= c <= end["clock"]]
                        self.assertGreater(len(home_steps), 1000)
                        # On stock before the move's first step, and not before the steps queued ahead of the home.
                        to_stock = [e for i, e in mine if i < si]
                        # One CHOPCONF write takes the driver from its registers to the stock ones.
                        self.assertEqual([e["minclock"] for e in to_stock].count(to_stock[-1]["minclock"]), 1)
                        self.assertEqual(to_stock[-1]["registers"], STOCK)
                        self.assertGreaterEqual(to_stock[-1]["minclock"], max(c for c in clocks if c < start["clock"]))
                        self.assertLessEqual(to_stock[-1]["minclock"], home_steps[0])
                        # Nothing during the move.
                        self.assertFalse([e for i, e in mine if si < i < ei])
                        # The tuned registers back after the move's last step, and before the next move's first.
                        back = [e for i, e in mine if ei < i < next_start]
                        back = [e for e in back if e["minclock"] == back[0]["minclock"]]
                        # And one write takes it back.
                        self.assertEqual(len(back), 1)
                        self.assertEqual(back[-1]["registers"], TUNED[name])
                        self.assertGreaterEqual(back[0]["minclock"], home_steps[-1])
                        after = [c for c in clocks if c > end["clock"]]
                        if after:
                            self.assertLessEqual(back[-1]["minclock"], after[0])
                    self.assertEqual(mine[-1][1]["registers"], TUNED[name])
                # The failed home's error comes after both drivers have their registers back.
                error = next(i for i, e in enumerate(events) if e["kind"] == "error")
                last_end = ends[-1][0]
                restored = {e["stepper"] for i, e in writes if last_end < i < error}
                self.assertEqual(restored, {"stepper_x", "stepper_y"})


if __name__ == "__main__":
    unittest.main()
