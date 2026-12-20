"""A firmware update keeps the operator's config changes across QIDI's package (installer/runtime/config_carry.py).

Issue #380's reporter lost `[shaketune]`, `[skew_correction]`, `max_velocity` and their input shaper damping ratios
at a QIDI firmware update and put them back by hand after each one. These tests install Valve Oil on QIDI's stock Max 4
01.01.07.01 config, make the operator's changes, run QIDI's package as its preinst does with 01.01.07.02's stock config,
and check what comes back against QIDI's real files.
"""
from __future__ import annotations

import configparser
import io
import os
import re
import shutil
import unittest
from pathlib import Path

from installer.runtime import config_carry, saved_calibration
from installer.runtime.backup import create_config_backup
from installer.runtime.cli import resolve_runtime_paths
from installer.runtime.klipper_cfg import AUTOSAVE_HEADER, option_value
from installer.runtime.manifest import load_manifest
from installer.runtime.reporter import PlainReporter
from installer.runtime.runner import run_install
from installer.tests.helpers import (REPO_ROOT, build_env, homing_sync_reset_fixture_bytes, moonraker_urlopen,
                                     stock_printer_data)

MANIFEST = load_manifest(REPO_ROOT / "installer/package.yaml")
MAX4 = MANIFEST.printer_for_firmware("01.01.07.01")
OLD, NEW = "01.01.07.01", "01.01.07.02"
STOCK = REPO_ROOT / "installer"


def stock_config(printer, firmware: str) -> Path:
    return STOCK / printer.stock_snapshot(firmware) / "config"


def klipper_read(text: str) -> configparser.RawConfigParser:
    """Klipper's own reading of a config file (klippy/configfile.py)."""
    parser = configparser.RawConfigParser(strict=False, inline_comment_prefixes=("#", ";"))
    parser.read_string(text)
    return parser


def qidi_package(config: Path, firmware: str, printer=MAX4) -> None:
    """QIDI's preinst and unpack: klipper-macros-qd goes, every other regular file whose name it doesn't keep goes
    (links stay), empty folders go, then the firmware's stock config is unpacked over what's left."""
    shutil.rmtree(config / "klipper-macros-qd", ignore_errors=True)
    for directory, _, files in os.walk(config, topdown=False, followlinks=False):
        for name in files:
            path = Path(directory) / name
            if not path.is_symlink() and name not in config_carry.KEPT_NAMES:
                path.unlink()
        if Path(directory) != config and not Path(directory).is_symlink() and not any(Path(directory).iterdir()):
            Path(directory).rmdir()
    shutil.copytree(stock_config(printer, firmware), config, dirs_exist_ok=True, symlinks=True)


def set_line(path: Path, pattern: str, replacement: str) -> None:
    text = path.read_text(encoding="utf-8")
    changed, count = re.subn(pattern, replacement, text, count=1, flags=re.M)
    assert count == 1, pattern
    path.write_text(changed, encoding="utf-8")


def add_to_body(path: Path, text: str) -> None:
    body = path.read_text(encoding="utf-8")
    position = body.find(AUTOSAVE_HEADER)
    path.write_text(body[:position] + text + "\n" + body[position:] if position >= 0 else body + text,
                    encoding="utf-8")


class ParserTests(unittest.TestCase):
    def test_every_stock_config_file_reads_as_klipper_reads_it(self):
        for printer in MANIFEST.printers:
            root = STOCK / printer.stock_snapshots
            if not root.is_dir():
                continue
            for firmware in sorted(path.name for path in root.iterdir()):
                config = root / firmware / "config"
                files = [config / "printer.cfg", config / "moonraker.conf",
                         *sorted((config / "klipper-macros-qd").glob("*.cfg"))]
                for path in files:
                    if not path.is_file():
                        continue
                    with self.subTest(printer=printer.id, firmware=firmware, file=path.name):
                        text = path.read_text(encoding="utf-8")
                        parser = klipper_read(text)
                        expected = {section: {option: config_carry._normalized(value.split("\n"))
                                              for option, value in parser.items(section)}
                                    for section in parser.sections()}
                        parsed = config_carry._parse(text)
                        self.assertEqual({section: {option: value for option, (value, _) in options.items()}
                                          for section, options in parsed.merged.items()}, expected)


class CarryTests(unittest.TestCase):
    def setUp(self):
        self.root = stock_printer_data(MANIFEST, OLD)
        self.paths = resolve_runtime_paths(bundle_root=REPO_ROOT, environ=build_env(
            self.root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats"))
        self.config = self.paths.config_root
        run_install(self.paths, MANIFEST, PlainReporter(io.StringIO()),
                    urlopen=moonraker_urlopen(saved_variables_path=self.config / "saved_variables.cfg"))

    def update(self):
        """The firmware update: backup and calibration capture, QIDI's package, the carry, the calibration restore."""
        backup = create_config_backup(printer_data_root=self.root, source_directory="config",
                                      backup_label="vo-before-install-carry-test")
        captured = saved_calibration.capture(self.config)
        qidi_package(self.config, NEW)
        kept = config_carry.carry(config_root=self.config, printer_data_root=self.root, backup_zip=backup,
                                  stock_root=stock_config(MAX4, OLD), manifest=MANIFEST, printer=MAX4, firmware=NEW)
        protected = {(patch.section, patch.option.lower()) for patch in MANIFEST.patches.set_options
                     if patch.file == "config/printer.cfg"}
        restored = saved_calibration.restore(self.config, captured, protected=protected, firmware=NEW)
        return kept, restored, backup

    def test_valve_oils_own_changes_are_not_the_operators(self):
        kept, _, _ = self.update()

        self.assertEqual((kept.files, kept.carried, kept.not_carried), ([], [], []))
        new = stock_config(MAX4, NEW)
        for name in ("printer.cfg", "moonraker.conf", "klipper-macros-qd/pause_resume_cancel.cfg"):
            body = (self.config / name).read_text(encoding="utf-8").split(AUTOSAVE_HEADER)[0]
            self.assertEqual(body, (new / name).read_text(encoding="utf-8").split(AUTOSAVE_HEADER)[0], name)

    def test_the_operators_changes_come_back_over_qidis_new_config(self):
        printer = self.config / "printer.cfg"
        add_to_body(printer, "[skew_correction]\n\n[input_shaper]\ndamping_ratio_x: 0.07   # measured\n"
                             "damping_ratio_y: 0.065\n\n[gcode_macro MY_PARK]\ngcode:\n  G1 X10 Y10 F6000\n"
                             "  M400\n")
        # The Q2's Valve Oil top speed, which Valve Oil never sets on a Max 4, so here it is the operator's.
        set_line(printer, r"^max_velocity\s*[:=].*$", "max_velocity: 500")
        set_line(printer, r"^square_corner_velocity.*\n", "")
        with printer.open("a", encoding="utf-8") as handle:
            handle.write("#*#\n#*# [skew_correction default]\n#*# xy_skew = 0.0012\n#*# xz_skew = 0.0\n"
                         "#*# yz_skew = 0.0\n")
        with (self.config / "moonraker.conf").open("a", encoding="utf-8") as handle:
            handle.write("\n[spoolman]\nserver: http://192.168.1.20:7912\n")
        set_line(self.config / "klipper-macros-qd/globals.cfg", r"^variable_load_length:.*$",
                 "variable_load_length: 110.0")
        set_line(self.config / "crowsnest.conf", r"^device:.*$", "device: /dev/v4l/by-id/usb-camera-index0")
        (self.config / "my_macros.cfg").write_text("[gcode_macro HELLO]\ngcode:\n  M117 hi\n", encoding="utf-8")
        for name, data in (("ShakeTune_results/belts/belts_20261201_101010.png", b"png"),
                           ("vo_shaketune/belts/20261201-101010.json", b"{}"),
                           ("vo_phase_correction/profile.json", b"{}"),
                           ("vo_chopper_tuning/registers.json", b"{}"),
                           ("printer-20261201_101010.cfg", b"[printer]\n")):
            (self.config / name).parent.mkdir(parents=True, exist_ok=True)
            (self.config / name).write_bytes(data)

        kept, restored, backup = self.update()

        self.assertEqual(kept.files, ["ShakeTune_results/belts/belts_20261201_101010.png", "my_macros.cfg",
                                      "vo_chopper_tuning/registers.json", "vo_phase_correction/profile.json",
                                      "vo_shaketune/belts/20261201-101010.json"])
        self.assertEqual(sorted(kept.carried), sorted([
            "klipper-macros-qd/globals.cfg [gcode_macro _km_globals] variable_load_length",
            "moonraker.conf [spoolman]", "printer.cfg [gcode_macro MY_PARK]", "printer.cfg [input_shaper]",
            "printer.cfg [printer] max_velocity", "printer.cfg [skew_correction]"]))
        self.assertEqual(kept.not_carried,
                         ["printer.cfg [printer] square_corner_velocity (you removed it, and QIDI's config has it)"])
        self.assertIn(str(backup), kept.summary(str(backup)))
        self.assertIn("skew_correction default", restored.carried)
        self.assertFalse((self.config / "printer-20261201_101010.cfg").exists())
        # Klipper reads the operator's values; the rest is QIDI's new config.
        text = printer.read_text(encoding="utf-8")
        parser = klipper_read(text)
        self.assertEqual(parser.get("printer", "max_velocity"), "500")
        self.assertEqual(parser.get("input_shaper", "damping_ratio_x"), "0.07")
        self.assertTrue(parser.has_section("skew_correction"))
        self.assertIn("xy_skew = 0.0012", text.split(AUTOSAVE_HEADER)[1])
        new = (stock_config(MAX4, NEW) / "printer.cfg").read_text(encoding="utf-8").split(AUTOSAVE_HEADER)[0]
        body = text.split(AUTOSAVE_HEADER)[0]
        kept_from = body.index("# Kept from before QIDI firmware 01.01.07.02 was installed")
        self.assertEqual(body[:kept_from].replace("max_velocity: 500", "max_velocity:800         ").rstrip(),
                         new.rstrip())
        self.assertEqual(klipper_read((self.config / "moonraker.conf").read_text(encoding="utf-8"))
                         .get("spoolman", "server"), "http://192.168.1.20:7912")
        self.assertEqual(klipper_read((self.config / "klipper-macros-qd/globals.cfg").read_text(encoding="utf-8"))
                         .get("gcode_macro _km_globals", "variable_load_length"), "110.0")
        self.assertEqual((self.config / "crowsnest.conf").read_bytes(),
                         (stock_config(MAX4, NEW) / "crowsnest.conf").read_bytes())

        # The install for the new firmware keeps the operator's max_velocity and sets Valve Oil's other values.
        later = stock_printer_data(MANIFEST, NEW)
        shutil.copyfile(printer, later / "config/printer.cfg")
        paths = resolve_runtime_paths(bundle_root=REPO_ROOT, environ=build_env(
            later, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats"))
        run_install(paths, MANIFEST, PlainReporter(io.StringIO()),
                    urlopen=moonraker_urlopen(saved_variables_path=paths.config_root / "saved_variables.cfg"))
        installed = (later / "config/printer.cfg").read_text(encoding="utf-8")
        self.assertEqual(option_value(installed, "printer", "max_velocity"), "500")
        self.assertEqual(option_value(installed, "stepper_x", "homing_speed"), "65")

    def test_nothing_is_carried_without_the_replaced_firmwares_stock_config(self):
        (self.config / "my_macros.cfg").write_text("[gcode_macro HELLO]\ngcode:\n  M117 hi\n", encoding="utf-8")
        backup = create_config_backup(printer_data_root=self.root, source_directory="config",
                                      backup_label="vo-before-install-carry-test")
        qidi_package(self.config, NEW)

        kept = config_carry.carry(config_root=self.config, printer_data_root=self.root, backup_zip=backup,
                                  stock_root=self.root / "no-such-snapshot", manifest=MANIFEST, printer=MAX4,
                                  firmware=NEW)

        self.assertEqual((kept.files, kept.carried), ([], []))
        self.assertEqual(len(kept.not_carried), 1)
        self.assertFalse((self.config / "my_macros.cfg").exists())

    def test_the_max4_fan_settings_survive_updates(self):
        # A Max 4 with its hotend fan on THR:PB10 shuts down at QIDI's fan check (QDE_002_002) once the nozzle
        # passes 50 C if the setting is lost, and printer.cfg goes back to THR:PA15 at every QIDI package.
        variables = self.config / "saved_variables.cfg"
        with variables.open("a", encoding="utf-8") as handle:
            handle.write("vo_board_fan_speed = 80\nvo_hotend_fan_pin = 'thr:pb10'\n")

        def saved():
            parser = configparser.ConfigParser()
            parser.read_string(variables.read_text(encoding="utf-8"))
            return {name: parser.get("Variables", name) for name in ("vo_board_fan_speed", "vo_hotend_fan_pin")}

        expected = {"vo_board_fan_speed": "80", "vo_hotend_fan_pin": "'thr:pb10'"}
        # A Valve Oil update installs over them and keeps them, with the Max 4's section installed again.
        run_install(self.paths, MANIFEST, PlainReporter(io.StringIO()),
                    urlopen=moonraker_urlopen(saved_variables_path=variables))
        self.assertEqual(saved(), expected)
        self.assertIn("[vo_max4_fans]", (self.config / "vo-macros/fans.cfg").read_text(encoding="utf-8"))

        # QIDI's postinst, with no saved_variables.cfg.bak, resets the file to its package's defaults, and the
        # firmware update puts the operator's back.
        captured = saved_calibration.capture(self.config)
        qidi_package(self.config, NEW)
        variables.write_text("[Variables]\nbox_count = 0\n", encoding="utf-8")
        restored = saved_calibration.restore(self.config, captured, protected=set(), firmware=NEW)
        self.assertEqual(restored.saved_variables, "restored")
        self.assertEqual(saved(), expected)

        # Copied back out of saved_variables.cfg.bak, the postinst strips the pin's quotes, and the update repairs it.
        variables.write_text("[Variables]\nvo_board_fan_speed = 80\nvo_hotend_fan_pin = thr:pb10\n", encoding="utf-8")
        self.assertEqual(saved_calibration.repair_saved_variables(variables), ["vo_hotend_fan_pin"])
        self.assertEqual(saved(), expected)


class StockSnapshotTests(unittest.TestCase):
    def test_every_firmware_a_release_updates_from_has_its_stock_config_in_the_bundle(self):
        # The carry compares the operator's config with QIDI's stock config for the firmware being replaced.
        for printer in MANIFEST.printers:
            target = printer.target_firmware
            for firmware in target.update_from_versions if target is not None else ():
                with self.subTest(printer=printer.id, firmware=firmware):
                    self.assertTrue((stock_config(printer, firmware) / "printer.cfg").is_file())


if __name__ == "__main__":
    unittest.main()


class AnotherPrintersValuesTests(unittest.TestCase):
    """A value Valve Oil sets only on another printer is the operator's on this one. The Plus 5 and the Smart 5 share
    QIDI version 01.01.02.01, so the printer's values are found by its firmware keys."""

    def update(self, printer_id, old, new, max_velocity):
        printer = MANIFEST.printer_for_firmware(old)
        self.assertEqual(printer.id, printer_id)
        root = stock_printer_data(MANIFEST, old, homing=homing_sync_reset_fixture_bytes())
        paths = resolve_runtime_paths(bundle_root=REPO_ROOT, environ=build_env(
            root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats"))
        config = paths.config_root
        run_install(paths, MANIFEST, PlainReporter(io.StringIO()),
                    urlopen=moonraker_urlopen(saved_variables_path=config / "saved_variables.cfg"))
        set_line(config / "printer.cfg", r"^max_velocity\s*[:=].*$", f"max_velocity: {max_velocity}")
        backup = create_config_backup(printer_data_root=root, source_directory="config",
                                      backup_label="vo-before-install-carry-test")
        qidi_package(config, new, printer)
        kept = config_carry.carry(config_root=config, printer_data_root=root, backup_zip=backup,
                                  stock_root=stock_config(printer, old), manifest=MANIFEST, printer=printer,
                                  firmware=new)
        return kept, klipper_read((config / "printer.cfg").read_text(encoding="utf-8")).get("printer", "max_velocity")

    def test_a_plus5_top_speed_set_to_the_max4s_is_kept(self):
        kept, value = self.update("plus5", "01.01.02.01", "01.01.02.02", "565")
        self.assertEqual(kept.carried, ["printer.cfg [printer] max_velocity"])
        self.assertEqual(value, "565")

    def test_the_plus5s_own_valve_oil_top_speed_is_not_carried(self):
        kept, value = self.update("plus5", "01.01.02.01", "01.01.02.02", "450")
        self.assertEqual(kept.carried, [])
        self.assertEqual(value, "600")

    def test_printers_sharing_a_qidi_version_keep_their_own_values(self):
        plus5, smart5 = MANIFEST.printer_for_firmware("01.01.02.01"), MANIFEST.printer_for_firmware("smart5-01.01.02.01")
        self.assertNotEqual(plus5.id, smart5.id)
        for printer, own, other in ((plus5, "450", "350"), (smart5, "350", "450")):
            with self.subTest(printer=printer.id):
                edits = config_carry.valve_oil_edits(MANIFEST, None, printer)
                self.assertTrue(edits.sets("printer.cfg", "printer", "max_velocity", own))
                self.assertFalse(edits.sets("printer.cfg", "printer", "max_velocity", other))


class BedMeshSettingsTests(unittest.TestCase):
    """The bed mesh area and probe count Valve Oil UI and the VO screen save (issue #744) are saved variables, which
    QIDI's package keeps and Valve Oil's install leaves, so they outlast both updates."""

    def test_they_survive_a_qidi_update_and_valve_oils_install_after_it(self):
        printer = MANIFEST.printer_for_firmware("01.01.02.01")
        root = stock_printer_data(MANIFEST, "01.01.02.01", homing=homing_sync_reset_fixture_bytes())
        paths = resolve_runtime_paths(bundle_root=REPO_ROOT, environ=build_env(
            root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats"))
        config = paths.config_root

        def install():
            run_install(paths, MANIFEST, PlainReporter(io.StringIO()),
                        urlopen=moonraker_urlopen(saved_variables_path=config / "saved_variables.cfg"))

        def saved():
            variables = configparser.RawConfigParser()
            variables.read(config / "saved_variables.cfg", encoding="utf-8")
            return {name: variables.get("Variables", name) for name in variables.options("Variables")
                    if name.startswith("vo_bed_mesh_")}

        install()
        with (config / "saved_variables.cfg").open("a", encoding="utf-8") as handle:
            handle.write("vo_bed_mesh_min = [30, 30]\nvo_bed_mesh_max = [290, 290]\n"
                         "vo_bed_mesh_probe_count = [11, 11]\n")
        expected = {"vo_bed_mesh_min": "[30, 30]", "vo_bed_mesh_max": "[290, 290]",
                    "vo_bed_mesh_probe_count": "[11, 11]"}
        install()
        self.assertEqual(saved(), expected)
        backup = create_config_backup(printer_data_root=root, source_directory="config",
                                      backup_label="vo-before-install-carry-test")
        qidi_package(config, "01.01.02.02", printer)
        config_carry.carry(config_root=config, printer_data_root=root, backup_zip=backup,
                           stock_root=stock_config(printer, "01.01.02.01"), manifest=MANIFEST, printer=printer,
                           firmware="01.01.02.02")
        install()
        self.assertEqual(saved(), expected)
