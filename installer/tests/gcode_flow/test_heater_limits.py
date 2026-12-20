"""Heater target limits (installer/klipper/extras/heater_limits.py) on every printer (issue #819).

QIDI's Klipper checked a heater's target only against max_temp, where it shuts the printer down, and a Box heater's
target_max_temp not at all, so the console, a macro, or a print file could set a QIDI Box heater past its advertised
65 °C and the nozzle, bed, and chamber up to the shutdown temperature, where a little overshoot shut the printer down.
A target above the limit now heats to the limit, the console says so, and a print asking for too much carries on.
QIDI's own M104, M140, M109, and M190 on the Max 4, Plus 5, and Smart 5 already hold to the same limits, silently
(heater_temp_limit's SET_HEATER_SCALING), so only the Q2's warn for them."""
from __future__ import annotations

import unittest

from installer.tests.gcode_flow import checks
from installer.tests.gcode_flow.printer import FIRMWARE, FlowPrinter
from installer.tests.gcode_flow.qidi import BoxSetup

# What QIDI advertises for each printer's nozzle, bed, and chamber (printer_profile.cfg).
LIMITS = {
    "max4": {"extruder": 370., "heater_bed": 120., "chamber": 65.},
    "plus5": {"extruder": 370., "heater_bed": 120., "chamber": 65.},
    "q2": {"extruder": 370., "heater_bed": 120., "chamber": 65.},
    "smart5": {"extruder": 300., "heater_bed": 80.},
}
BOX_LIMIT = 65.


class HeaterLimitTests(checks.FlowTestCase):
    def printer(self, printer_id):
        return FlowPrinter(printer_id, box=BoxSetup(boxes=1, enable_box=1, tools={0: "slot0"},
                                                    loaded_slot="slot0", current_tool=0))

    def warnings(self, printer):
        return [line for line in printer.responses.lines if "limit, so it heats to" in line]

    def test_every_heater_is_held_to_the_printers_limits(self):
        for printer_id in (*FIRMWARE, "q2"):
            with self.subTest(printer=printer_id):
                printer = self.printer(printer_id)
                limits = {**LIMITS[printer_id], "heater_box1": BOX_LIMIT}
                self.assertEqual(printer.status("vo_heater_limits")["limits"], limits)
                for heater, limit in limits.items():
                    printer.command("SET_HEATER_TEMPERATURE HEATER=%s TARGET=%d" % (heater, limit + 3))
                checks.assert_no_errors(self, printer)
                self.assertEqual(printer.status("heater_generic heater_box1")["target"], BOX_LIMIT)
                self.assertEqual(printer.status("heater_bed")["target"], limits["heater_bed"])
                self.assertEqual(printer.status("extruder")["target"], limits["extruder"])
                if "chamber" in limits:
                    self.assertEqual(printer.status("heater_generic chamber")["target"], limits["chamber"])
                self.assertEqual(len(self.warnings(printer)), len(limits))
                printer.command("M140 S%d\nM104 S%d" % (limits["heater_bed"] + 4, limits["extruder"] + 4))
                checks.assert_no_errors(self, printer)
                self.assertEqual(printer.status("heater_bed")["target"], limits["heater_bed"])
                self.assertEqual(printer.status("extruder")["target"], limits["extruder"])

    def test_targets_at_or_below_the_limit_are_set_as_given(self):
        for printer_id in (*FIRMWARE, "q2"):
            with self.subTest(printer=printer_id):
                printer = self.printer(printer_id)
                limits = LIMITS[printer_id]
                printer.command("SET_HEATER_TEMPERATURE HEATER=heater_box1 TARGET=%d" % (BOX_LIMIT,))
                printer.command("M140 S%d" % (limits["heater_bed"],))
                printer.command("M104 S220")
                self.assertEqual(printer.status("heater_generic heater_box1")["target"], BOX_LIMIT)
                self.assertEqual(printer.status("heater_bed")["target"], limits["heater_bed"])
                self.assertEqual(printer.status("extruder")["target"], 220.)
                printer.command("M140 S0")
                self.assertEqual(printer.status("heater_bed")["target"], 0.)
                self.assertEqual(self.warnings(printer), [])

    def test_a_print_asking_for_too_much_heats_to_the_limit_and_carries_on(self):
        """A print file's hotter bed and nozzle heat to the limit, and the slicer pack's filament-change wait for a
        hotter filament waits for the limit instead of not at all. A repeated request warns once."""
        for printer_id in (*FIRMWARE, "q2"):
            with self.subTest(printer=printer_id):
                printer = self.printer(printer_id)
                limits = LIMITS[printer_id]
                bed, nozzle = limits["heater_bed"] + 5, limits["extruder"] + 25
                printer.start_print("\n".join((
                    "M140 S%d" % (bed,), "M140 S%d" % (bed,),
                    "M104 S%d" % (nozzle,), "M109.0 S%d" % (nozzle,),
                    "G1 X160 Y150 E0.5 F3000", "")))
                checks.assert_no_errors(self, printer)
                self.assertEqual(printer.status("print_stats")["state"], "complete")
                self.assertEqual(printer.status("heater_bed")["target"], limits["heater_bed"])
                self.assertGreaterEqual(printer.status("extruder")["temperature"], limits["extruder"] - 1)
                self.assertEqual(len(self.warnings(printer)), 2 if printer_id == "q2" else 0)


if __name__ == "__main__":
    unittest.main()
