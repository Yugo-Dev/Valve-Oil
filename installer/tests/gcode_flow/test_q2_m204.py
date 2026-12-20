"""M204 on the Q2 (issue #820). QIDI's Q2 M204 macro failed with "'s' is undefined" on a bare M204, or P or T alone,
which stopped a print. Valve Oil removes it, so Klipper's own M204 runs as on the other printers."""
from __future__ import annotations

import unittest

from installer.tests.gcode_flow import checks
from installer.tests.gcode_flow.printer import FlowPrinter
from installer.tests.gcode_flow.qidi import BoxSetup


class Q2M204Tests(checks.FlowTestCase):
    def test_m204_sets_the_acceleration_it_did_on_stock(self):
        for command, accel in (("M204 S4000", 4000.), ("M204 P4000 T5000", 4000.), ("M204 P6000 T3000", 3000.)):
            with self.subTest(command=command):
                printer = FlowPrinter("q2", box=BoxSetup())
                printer.command(command)
                checks.assert_no_errors(self, printer)
                self.assertEqual(printer.toolhead.max_accel, accel)

    def test_an_incomplete_m204_in_a_print_changes_nothing_and_the_print_carries_on(self):
        for command in ("M204", "M204 P4000", "M204 T5000"):
            with self.subTest(command=command):
                printer = FlowPrinter("q2", box=BoxSetup())
                printer.start_print("\n".join(("M204 S3000", command, "G1 X160 Y150 F6000", "")))
                checks.assert_no_errors(self, printer)
                self.assertEqual(printer.toolhead.max_accel, 3000.)
                self.assertIn('// Invalid M204 command "%s"' % (command,), printer.responses.lines)
                self.assertTrue(any(move.xy_moved for move in printer.toolhead.moves))
                self.assertEqual(printer.status("print_stats")["state"], "complete")


if __name__ == "__main__":
    unittest.main()
