from __future__ import annotations

import contextlib
import dataclasses
import functools
import hashlib
import io
import json
import os
import pwd
import shlex
import shutil
import socket
import subprocess
import tarfile
import time
import types
import unittest
import urllib.error
import urllib.parse
from datetime import datetime
from pathlib import Path
from unittest import mock
from zoneinfo import ZoneInfo

from installer.runtime import box_enablement, errors, klipper_cfg, klipper_tree, messages, process_restart
from installer.runtime.box_enablement import (
    SavedVariablePersistenceError,
    detect_box_enablement_opportunity,
    maybe_reconcile_tool_slots_after_box_count_change,
    maybe_write_required_tool_slot_variables,
    saved_variable_verify_marker_path,
)
from installer.runtime import (auto_update, firmware_update, install_screen, printer_time_zone, sudo, update_window,
                               valve_oil_status)
from installer.runtime.board_images import load_board_manifest, pinned_board_image
from installer.runtime.errors import InstallerError
from installer.runtime.safety import THR_RECOVERY_MARKER
from installer.runtime.auto_update import (
    AutoUpdateError,
    LOCK_HELD_ENV,
    SYSTEM_ROOT_ENV,
    TIMER_CONTENT,
    TIMER_NAME,
    enrollment_path,
    run_auto_update_check,
    staging_root,
    state_path,
)
from installer.runtime.cli import main, parse_args
from installer.runtime.locking import acquire
from installer.runtime.backup import load_backup_snapshot, snapshot_runtime_tree
from installer.runtime.bootstrap import INSTALL_NICE_ENV, copy_bundle
from installer.runtime.cli import resolve_runtime_paths
from installer.runtime.compatibility import load_supported_upgrade_sources
from installer.runtime.errors import (
    ActivePrintError,
    PreflightTargetsError,
    PrinterStateError,
    UnsupportedFirmwareError,
)
from installer.runtime.firmware import detect_supported_firmware
from installer.runtime.manifest import active_patch_entries, load_manifest
from installer.runtime.preflight import build_install_preflight_report
from installer.runtime.naming import BUNDLE_ROOT_NAME, CACHE_DIRECTORY, LEGACY_BUNDLE_ROOT_NAME, LEGACY_CACHE_DIRECTORIES
from installer.runtime.models import (
    InstalledState,
    ManagedTreeState,
    PatchLedgerEntry,
)
from installer.runtime.reporter import PlainReporter
from installer.runtime.restore_helper import RestoreHelperError, run_restore_helper
from installer.runtime.runner import run_install
from installer.runtime.state_file import load_installed_state, write_installed_state
from installer.runtime.uninstall import run_uninstall
from installer.tests.helpers import (
    without_klipper_tree_refusal,
    REPO_ROOT,
    _JsonResponse,
    build_env,
    fake_host_run,
    fake_system_root,
    homing_fixture_bytes,
    homing_smart5_fixture_bytes,
    homing_sync_reset_26_11_18_1_bytes,
    homing_sync_reset_fixture_bytes,
    moonraker_urlopen,
    snapshot_tree,
    stock_printer_data,
    temp_path,
)


DESIRED_HOMING_SHA256 = "b6542c5a288fa159ff0b9ed80dacae8264964da9a65fd5c9fe0aa4c4ac43b76e"
SYNC_RESET_DESIRED_HOMING_SHA256 = "104c28418a13fdcd38202447e454308fc36db84dafbfb3d4773c0be6062d057e"
SOURCE_CASES = (
    ("01.01.06.03", "standard", DESIRED_HOMING_SHA256),
    ("01.01.06.04", "standard", DESIRED_HOMING_SHA256),
    ("01.01.06.04", "sync-reset", SYNC_RESET_DESIRED_HOMING_SHA256),
    ("01.01.06.05", "sync-reset", SYNC_RESET_DESIRED_HOMING_SHA256),
)
# Restoring a source writes back the recorded preimage whatever the variant, so restore paths need one case per
# payload family and firmware config group, not every admitted variant.
RESTORE_CASES = (SOURCE_CASES[0], SOURCE_CASES[3])
# The Q2C runs the Q2's support on its own stock files.
Q2_FIRMWARES = ("q2-01.01.03.04", "q2c-01.01.03.04")


def _klipper_systemctl(saved_variables_path: Path, *, state: str = "active", stop_fails: bool = False):
    """A `run` for the Klipper service: records each sudo systemctl verb with saved_variables.cfg as it was then."""
    calls = []

    def run(command, **kwargs):
        if command[:2] == ["systemctl", "show"]:
            return subprocess.CompletedProcess(command, 0, stdout=f"ActiveState={state}\n")
        if command[:4] != ["sudo", "-S", "-p", ""]:
            raise AssertionError(f"Unexpected command: {command}")
        inner = command[4:]
        if inner == ["-k", "-v"]:
            return subprocess.CompletedProcess(command, 0)
        if inner[:1] != ["systemctl"] or inner[2:] != ["klipper.service"]:
            raise AssertionError(f"Unexpected sudo command: {command}")
        calls.append((inner[1], saved_variables_path.read_bytes()))
        return subprocess.CompletedProcess(command, 1 if stop_fails and inner[1] == "stop" else 0)

    return calls, run


def _section_hashes(data: bytes) -> dict[str, str]:
    text = data.decode("utf-8").replace("\r\n", "\n")
    names = [line[1:line.index("]")] for line in text.splitlines() if line.startswith("[") and "]" in line]
    return {
        name: klipper_cfg.normalized_section_sha256(klipper_cfg.resolve_unique_section(text, name).text)
        for name in names
    }


@without_klipper_tree_refusal
class SourcePatchLifecycleMatrixTests(unittest.TestCase):
    def setUp(self):
        self.manifest = load_manifest(REPO_ROOT / "installer/package.yaml")
        self.compatibility = load_supported_upgrade_sources(
            REPO_ROOT / "installer/supported_upgrade_sources.yaml"
        )

    def _fixture(self, firmware: str, *, source_variant: str = "standard"):
        printer = self.manifest.printer_for_firmware(firmware)
        stock_source = (
            homing_smart5_fixture_bytes()
            if printer.id == "smart5"
            # The Q2 and Q2C ship the Max 4 01.01.06.04 homing.py.
            else homing_fixture_bytes("01.01.06.04")
            if printer.id in ("q2", "q2c")
            else homing_sync_reset_fixture_bytes()
            if source_variant == "sync-reset"
            else homing_fixture_bytes(firmware)
        )
        printer_root = stock_printer_data(self.manifest, firmware, homing=stock_source)
        paths = resolve_runtime_paths(
            bundle_root=REPO_ROOT,
            environ=build_env(
                printer_root,
                moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
            ),
        )
        return printer_root, paths, stock_source

    def _fixture_urlopen(self, printer_root, *, state="standby"):
        return moonraker_urlopen(
            state,
            saved_variables_path=printer_root / "config/saved_variables.cfg",
        )

    def _run_install(self, paths, *, environ=None, manifest=None):
        return run_install(
            paths,
            manifest or self.manifest,
            PlainReporter(io.StringIO()),
            urlopen=moonraker_urlopen(
                saved_variables_path=paths.config_root / "saved_variables.cfg"
            ),
            environ=environ,
        )

    @staticmethod
    def _installed_bundle(printer_root: Path, prefix: str, name: str = BUNDLE_ROOT_NAME) -> Path:
        """The bundle the update check runs from, in the printer user's home."""
        bundle_root = printer_root.parent / name
        bundle_root.mkdir()
        (bundle_root / "install.sh").write_text("#!/bin/sh\n", encoding="utf-8")
        for name in ("installer", "firmware", "scripts"):
            (bundle_root / name).symlink_to(REPO_ROOT / name)
        return bundle_root

    def _assert_homing_speed(self, printer_root: Path, value: str) -> None:
        text = (printer_root / "config/printer.cfg").read_text(encoding="utf-8")
        for stepper in ("stepper_x", "stepper_y"):
            self.assertEqual(
                klipper_cfg.resolve_unique_option(text, stepper, "homing_speed").value,
                value,
            )

    def _assert_speeds(self, printer_root: Path, **values: str) -> None:
        text = (printer_root / "config/printer.cfg").read_text(encoding="utf-8")
        options = {"max_velocity": ("printer", "max_velocity"),
                   "bed_mesh": ("bed_mesh", "speed"),
                   "z_tilt": ("z_tilt", "speed")}
        for name, value in values.items():
            section, option = options[name]
            self.assertEqual(
                klipper_cfg.resolve_unique_option(text, section, option).value, value)

    def _assert_homing_retract_speed(self, printer_root: Path, value: str) -> None:
        text = (printer_root / "config/printer.cfg").read_text(encoding="utf-8")
        for stepper in ("stepper_x", "stepper_y"):
            self.assertEqual(
                klipper_cfg.resolve_unique_option(text, stepper, "homing_retract_speed").value,
                value,
            )

    def test_fresh_stock_install_applies_source_and_records_preimage_for_all_variants(self):
        for firmware, source_variant, desired_sha256 in SOURCE_CASES:
            with self.subTest(firmware=firmware, source_variant=source_variant):
                printer_root, paths, stock_source = self._fixture(
                    firmware, source_variant=source_variant
                )
                self._run_install(paths)

                self._assert_homing_speed(printer_root, "65")
                self._assert_homing_retract_speed(printer_root, "500.0")
                self.assertEqual(
                    hashlib.sha256(
                        (paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes()
                    ).hexdigest(),
                    desired_sha256,
                )
                state = load_installed_state(
                    printer_root / "config/vo_state.yaml"
                )
                self.assertEqual(len(state.source_patches), 1)
                entry = state.source_patches[0]
                self.assertEqual(entry.firmware, firmware)
                self.assertEqual(entry.original_bytes, stock_source)
                self.assertEqual(entry.original_sha256, hashlib.sha256(stock_source).hexdigest())

    def test_install_takes_over_a_patched_source_an_unfinished_install_never_recorded(self):
        # A power cut can stop an install after it patched homing.py and before it wrote its state.
        for left_by, homing in (("26.11.18.1", homing_sync_reset_26_11_18_1_bytes()),
                                ("this release", (REPO_ROOT / "installer/klipper/qidi/homing-sync-reset.py").read_bytes())):
            with self.subTest(left_by=left_by):
                printer_root, paths, stock_source = self._fixture("01.01.07.01", source_variant="sync-reset")
                homing_path = paths.managed_klipper_root / "klippy/extras/homing.py"
                homing_path.write_bytes(homing)

                self._run_install(paths)

                self.assertEqual(hashlib.sha256(homing_path.read_bytes()).hexdigest(),
                                 SYNC_RESET_DESIRED_HOMING_SHA256)
                state = load_installed_state(printer_root / "config/vo_state.yaml")
                self.assertEqual([entry.original_bytes for entry in state.source_patches], [stock_source])
                run_uninstall(
                    paths,
                    self.manifest,
                    self.compatibility,
                    PlainReporter(io.StringIO()),
                    input_stream=io.StringIO("Y\n"),
                    urlopen=self._fixture_urlopen(printer_root),
                )
                self.assertEqual(homing_path.read_bytes(), stock_source)

    def test_uninstall_restores_a_section_an_unfinished_install_deleted_before_any_record(self):
        # An install that deletes QIDI's sections and then dies leaves no record of them; earlier releases then
        # recorded only the section's hash, and uninstall wrote that hash into printer.cfg.
        section = "filament_switch_sensor filament_switch_sensor"
        for recorded in ("this release", "an earlier release"):
            with self.subTest(recorded=recorded):
                printer_root, paths, _ = self._fixture("01.01.07.01", source_variant="sync-reset")
                cfg = printer_root / "config/printer.cfg"
                stock_text = klipper_cfg.resolve_unique_section(cfg.read_text(encoding="utf-8"), section).text
                cfg.write_text(klipper_cfg.delete_section(cfg.read_text(encoding="utf-8"), section), encoding="utf-8")
                self._run_install(paths)
                state_path = printer_root / "config/vo_state.yaml"
                if recorded == "an earlier release":
                    state = load_installed_state(state_path)
                    write_installed_state(state_path, dataclasses.replace(state, patch_ledger=tuple(
                        dataclasses.replace(entry, expected=klipper_cfg.normalized_section_sha256(stock_text))
                        if entry.section == section else entry
                        for entry in state.patch_ledger)))

                run_uninstall(
                    paths,
                    self.manifest,
                    self.compatibility,
                    PlainReporter(io.StringIO()),
                    input_stream=io.StringIO("Y\n"),
                    urlopen=self._fixture_urlopen(printer_root),
                )

                self.assertEqual(
                    klipper_cfg.resolve_unique_section(cfg.read_text(encoding="utf-8"), section).text.strip(),
                    stock_text.strip())

    def test_install_refuses_firmware_whose_soc_file_names_another_printer(self):
        for firmware, other_prefix in (("01.01.07.01", "QD_PLUS5_SOC_"), ("01.01.02.01", "QD_MAX4_SOC_")):
            with self.subTest(firmware=firmware):
                printer_root, paths, _ = self._fixture(firmware, source_variant="sync-reset")
                (printer_root / "firmware_manifest.json").write_text(
                    json.dumps({"SOC": {"file": f"{other_prefix}{firmware}_Release_NA", "version": firmware}}),
                    encoding="utf-8",
                )
                before = (printer_root / "config/printer.cfg").read_bytes()

                with self.assertRaises(UnsupportedFirmwareError):
                    self._run_install(paths)

                self.assertEqual((printer_root / "config/printer.cfg").read_bytes(), before)
                self.assertFalse((printer_root / "config/vo_state.yaml").exists())

    def test_firmware_shared_by_two_printers_needs_the_soc_file_name(self):
        # The Plus 5 and Smart 5 both ship 01.01.02.01; without the SOC file name the printer is unknown.
        printer_root, paths, _ = self._fixture("01.01.02.01", source_variant="sync-reset")
        (printer_root / "firmware_manifest.json").write_text(
            json.dumps({"SOC": {"version": "01.01.02.01"}}), encoding="utf-8"
        )
        before = (printer_root / "config/printer.cfg").read_bytes()

        with self.assertRaises(UnsupportedFirmwareError):
            self._run_install(paths)

        self.assertEqual((printer_root / "config/printer.cfg").read_bytes(), before)
        self.assertFalse((printer_root / "config/vo_state.yaml").exists())

    def test_smart5_install_uses_the_smart5_baseline_and_uninstall_restores_it(self):
        printer_root, paths, stock_source = self._fixture("smart5-01.01.02.01")
        stock = {
            name: (printer_root / "config" / name).read_bytes()
            for name in ("printer.cfg", "klipper-macros-qd/kinematics.cfg", "klipper-macros-qd/filament.cfg",
                         "klipper-macros-qd/qd_macro.cfg", "klipper-macros-qd/fans.cfg")
        }
        self._run_install(paths)

        state = load_installed_state(printer_root / "config/vo_state.yaml")
        self.assertEqual(state.runtime_firmware, "smart5-01.01.02.01")
        printer_cfg = (printer_root / "config/printer.cfg").read_text(encoding="utf-8")
        # Motor-stall homing stays QIDI's until measured on a Smart 5. Its top speed is 350 mm/s, probing travel included.
        for stepper in ("stepper_x", "stepper_y"):
            self.assertEqual(klipper_cfg.resolve_unique_option(printer_cfg, stepper, "homing_speed").value, "50")
            self.assertEqual(klipper_cfg.resolve_unique_option(printer_cfg, stepper, "homing_retract_dist").value, "50.0")
        self.assertEqual(klipper_cfg.resolve_unique_option(printer_cfg, "stepper_z", "homing_retract_dist").value, "10.0")
        self._assert_speeds(printer_root, max_velocity="350", bed_mesh="350")
        self.assertEqual(
            klipper_cfg.resolve_unique_option(printer_cfg, "virtual_sdcard", "on_error_gcode").value,
            "VO_CANCEL_PRINT_ON_ERROR",
        )
        self.assertFalse(klipper_cfg.has_section(printer_cfg, "filament_switch_sensor filament_switch_sensor"))
        self.assertIn(b"\r\n", (printer_root / "config/printer.cfg").read_bytes())

        installed = printer_root / "config/vo-macros"
        homing = (installed / "homing.cfg").read_text(encoding="utf-8")
        self.assertIn("SET_SECOND_HOMING ENABLE=1", homing)
        self.assertNotIn("SET_TMC_CURRENT", homing)
        self.assertNotIn("SET_HOMING_MODE", homing)
        profile = (installed / "printer_profile.cfg").read_text(encoding="utf-8")
        self.assertIn("variable_cutter_approach_x: 165", profile)
        self.assertIn("variable_cutter_press_x: 180", profile)
        # No Smart 5 Box load has been traced, so no Box motion default is saved.
        saved_variables = (printer_root / "config/saved_variables.cfg").read_text(encoding="utf-8")
        self.assertNotIn("vo_box_load_fast_length", saved_variables)
        self.assertEqual(
            hashlib.sha256((paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes()).hexdigest(),
            "9121c7218f2860ab4ffd731b4aeaac77a68bb7b2be067cab91c2c183fd1eb37f",
        )
        # Issue #414: Klipper of earlier releases moved QIDI's filaments above the Smart 5's 315 C out of QIDI's list,
        # recording each with the entry before it, and uninstall puts them back where they were.
        database = printer_root.parent / "filament_config"
        database.mkdir()
        qidi = {"QIDI PLA Basic": {"filament_id": "QFA00", "nozzle_temperature": [190, 240]},
                "QIDI PPS-CF": {"filament_id": "QFP01", "nozzle_temperature": [300, 350]},
                "QIDI PET-CF": {"filament_id": "QFT01", "nozzle_temperature": [280, 320]},
                "Generic PLA": {"filament_id": "QFA90", "nozzle_temperature": [190, 240]}}
        qidi_list = json.dumps(qidi, indent=2) + "\n"
        moved = {name: qidi[name] for name in ("QIDI PLA Basic", "Generic PLA")}
        record = [{"name": "QIDI PPS-CF", "after": "QIDI PLA Basic", "entry": qidi["QIDI PPS-CF"]},
                  {"name": "QIDI PET-CF", "after": "QIDI PPS-CF", "entry": qidi["QIDI PET-CF"]}]
        for nozzle in ("0.2", "0.4", "0.6", "0.8"):
            (database / f"filament-{nozzle}.json").write_text(json.dumps(moved, indent=2) + "\n", encoding="utf-8")
        (printer_root / ".vo_removed_filaments.json").write_text(json.dumps(
            {"schema": 1, "database_dir": str(database), "filaments": {nozzle: record for nozzle in ("0.2", "0.4", "0.6", "0.8")}}),
            encoding="utf-8")

        run_uninstall(
            paths,
            self.manifest,
            self.compatibility,
            PlainReporter(io.StringIO()),
            input_stream=io.StringIO("Y\n"),
            urlopen=self._fixture_urlopen(printer_root),
        )
        for name, data in stock.items():
            with self.subTest(restored=name):
                restored = (printer_root / "config" / name).read_bytes()
                self.assertEqual(restored.count(b"\n"), restored.count(b"\r\n"))
                self.assertEqual(_section_hashes(restored), _section_hashes(data))
        self.assertFalse(installed.exists())
        restored = json.loads((database / "filament-0.4.json").read_text(encoding="utf-8"))
        # QIDI's filaments are back in their places.
        self.assertEqual(list(restored)[:4], list(json.loads(qidi_list)))
        self.assertFalse((printer_root / ".vo_removed_filaments.json").exists())
        self.assertEqual((paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes(), stock_source)

    def test_plus5_install_uses_the_plus5_baseline_and_uninstall_restores_it(self):
        printer_root, paths, stock_source = self._fixture("01.01.02.01", source_variant="sync-reset")
        stock = {
            name: (printer_root / "config" / name).read_bytes()
            for name in ("printer.cfg", "klipper-macros-qd/kinematics.cfg", "klipper-macros-qd/filament.cfg",
                         "klipper-macros-qd/fans.cfg")
        }
        self._run_install(paths)

        printer_cfg = (printer_root / "config/printer.cfg").read_text(encoding="utf-8")
        # Sensorless X/Y homing stays single-touch at 55 mm/s. The open-loop X/Y motors top out at 450 mm/s,
        # probing travel included.
        for stepper in ("stepper_x", "stepper_y"):
            self.assertEqual(klipper_cfg.resolve_unique_option(printer_cfg, stepper, "homing_speed").value, "55")
            self.assertEqual(klipper_cfg.resolve_unique_option(printer_cfg, stepper, "homing_retract_dist").value, "0")
        self._assert_speeds(printer_root, max_velocity="450", bed_mesh="450", z_tilt="450")
        self.assertEqual(
            klipper_cfg.resolve_unique_option(printer_cfg, "virtual_sdcard", "on_error_gcode").value,
            "VO_CANCEL_PRINT_ON_ERROR",
        )
        self.assertFalse(klipper_cfg.has_section(printer_cfg, "filament_switch_sensor filament_switch_sensor"))
        self.assertIn(b"\r\n", (printer_root / "config/printer.cfg").read_bytes())
        kinematics = (printer_root / "config/klipper-macros-qd/kinematics.cfg").read_text(encoding="utf-8")
        self.assertFalse(klipper_cfg.has_section(kinematics, "homing_override"))
        # QIDI's M84, the file's last section with no line break after it, is Valve Oil's; uninstall puts it back
        # before homing_override, which leaves a line break after it that QIDI's didn't have.
        self.assertFalse(klipper_cfg.has_section(kinematics, "gcode_macro M84"))

        installed = printer_root / "config/vo-macros"
        homing = (installed / "homing.cfg").read_text(encoding="utf-8")
        self.assertIn("SET_TMC_CURRENT STEPPER=stepper_x", homing)
        self.assertNotIn("ENFORCE_MODE", homing)
        self.assertNotIn("SET_HOMING_MODE", homing)
        self.assertIn("switch_pin: !THR:PA1", (installed / "printer_profile.cfg").read_text(encoding="utf-8"))
        # The Plus 5 gets its own Box motion defaults: a fast push long enough to reach the toolhead sensor.
        saved_variables = (printer_root / "config/saved_variables.cfg").read_text(encoding="utf-8")
        self.assertEqual(
            klipper_cfg.resolve_unique_option(saved_variables, "Variables", "vo_box_load_fast_length").value, "850"
        )
        self.assertNotIn("vo_box_load_approach_speed =", saved_variables)
        self.assertEqual(
            hashlib.sha256((paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes()).hexdigest(),
            SYNC_RESET_DESIRED_HOMING_SHA256,
        )

        run_uninstall(
            paths,
            self.manifest,
            self.compatibility,
            PlainReporter(io.StringIO()),
            input_stream=io.StringIO("Y\n"),
            urlopen=self._fixture_urlopen(printer_root),
        )
        # Uninstall puts a removed section back at the end of its file, in the file's line endings.
        for name, data in stock.items():
            with self.subTest(restored=name):
                restored = (printer_root / "config" / name).read_bytes()
                self.assertEqual(restored.count(b"\n"), restored.count(b"\r\n"))
                self.assertEqual(_section_hashes(restored), _section_hashes(data))
        self.assertFalse(installed.exists())
        self.assertEqual((paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes(), stock_source)

    def test_uninstall_takes_the_tuned_chopper_registers_out_of_the_save_config_block(self):
        # Without vo_chopper_tuning nothing puts the stock chopper registers in place for the X/Y sensorless home, so
        # the drivers go back to the stock registers they homed on before. The saved input shaper and the tuning
        # results stay.
        printer_root, paths, _ = self._fixture("01.01.02.01", source_variant="sync-reset")
        self._run_install(paths)
        cfg = printer_root / "config/printer.cfg"
        text = cfg.read_bytes().decode("utf-8")
        self.assertIn(klipper_cfg.AUTOSAVE_HEADER, text)
        tuned = ("#*#\n#*# [tmc2240 stepper_x]\n#*# driver_tbl = 1\n#*# driver_toff = 4\n#*# driver_hstrt = 3\n"
                 "#*# driver_hend = 2\n#*# driver_tpfd = 4\n#*# driver_semin = 2\n#*#\n#*# [tmc2240 stepper_y]\n"
                 "#*# driver_tbl = 1\n#*# driver_toff = 5\n#*# driver_hstrt = 2\n#*# driver_hend = 3\n"
                 "#*# driver_tpfd = 4\n#*#\n#*# [bed_mesh default]\n#*# version = 1\n")
        cfg.write_bytes((text.rstrip("\r\n") + "\n" + tuned).replace("\r\n", "\n").replace("\n", "\r\n").encode())
        results = printer_root / "config/vo_chopper_tuning/registers.json"
        results.parent.mkdir()
        results.write_text("{}", encoding="utf-8")

        run_uninstall(paths, self.manifest, self.compatibility, PlainReporter(io.StringIO()),
                      input_stream=io.StringIO("Y\n"), urlopen=self._fixture_urlopen(printer_root))

        data = cfg.read_bytes()
        self.assertEqual(data.count(b"\n"), data.count(b"\r\n"))
        block = data.decode("utf-8").replace("\r\n", "\n").split(klipper_cfg.AUTOSAVE_HEADER)[1]
        self.assertEqual(block, "\n#*# DO NOT EDIT THIS BLOCK OR BELOW. The contents are auto-generated.\n#*#\n"
                                "#*# [input_shaper]\n#*# shaper_type_x = ei\n#*# shaper_freq_x = 54.4\n"
                                "#*# shaper_type_y = mzv\n#*# shaper_freq_y = 36.2\n#*#\n"
                                "#*# [tmc2240 stepper_x]\n#*# driver_semin = 2\n#*#\n"
                                "#*# [bed_mesh default]\n#*# version = 1\n")
        self.assertTrue(results.is_file())

    def test_q2_firmware_is_identified_by_its_soc_file_name(self):
        for key in Q2_FIRMWARES:
            with self.subTest(firmware=key):
                printer_root, paths, _ = self._fixture(key)
                printer, firmware = detect_supported_firmware(paths.firmware_manifest_path, self.manifest)
                self.assertEqual((printer.id, firmware), (key.split("-")[0], key))
        # Q2 firmware that package.yaml doesn't list (older, or between listed versions) is not supported.
        for version in ("01.01.02.01", "01.01.03.02", "01.01.03.03", "V1.1.1"):
            with self.subTest(version=version):
                (printer_root / "firmware_manifest.json").write_text(
                    json.dumps({"SOC": {"file": f"QD_Q2_SOC_{version}_Release_NA", "version": version}}),
                    encoding="utf-8",
                )
                with self.assertRaises(UnsupportedFirmwareError):
                    detect_supported_firmware(paths.firmware_manifest_path, self.manifest)

    def test_older_firmware_on_a_known_printer_says_to_update_qidis_firmware_first(self):
        # The installer updates QIDI's firmware only from the versions it lists, and QIDI's Q2 package mirror has no
        # 01.01.03.02. A Q2 still on it is told, over SSH and through an automatic update, to update with QIDI's own
        # update first. A printer the release doesn't know gets the plain refusal.
        version = self.manifest.package.version
        cases = (
            ('{"SOC": {"file": "QD_Q2_SOC_01.01.03.02_Release_NA", "version": "01.01.03.02"}}',
             f"This QIDI Q2 runs QIDI firmware 01.01.03.02. Valve Oil {version} supports 01.01.03.04 on it. Update "
             "the printer to QIDI firmware 01.01.03.04 with QIDI's update on its touchscreen first, then install "
             "Valve Oil again."),
            ('{"SOC": {"file": "QD_Q3_SOC_01.01.01.01_Release_NA", "version": "01.01.01.01"}}',
             messages.YOUR_FIRMWARE_VERSION_IS_NOT_SUPPORTED),
        )
        for manifest_text, message in cases:
            with self.subTest(manifest=manifest_text):
                printer_root, paths, _ = self._fixture("q2-01.01.03.04")
                (printer_root / "firmware_manifest.json").write_text(manifest_text, encoding="utf-8")
                env = build_env(printer_root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats")
                before = snapshot_tree(printer_root / "config")
                outputs = []

                def install(command, **kwargs):
                    # install.sh, with the environment the update gives it.
                    output = io.StringIO()
                    with mock.patch("installer.runtime.cli.ensure_klipper_ready_for_new_install"):
                        code = main(["install", "--yes", "--plain"], bundle_root=REPO_ROOT, environ=kwargs["env"],
                                    stream=output)
                    outputs.append(output.getvalue())
                    return subprocess.CompletedProcess(command, code)

                # Over SSH.
                self.assertEqual(install(["install.sh"], env=env).returncode, 1)
                self.assertIn(message, outputs[-1])

                # Through an automatic update, which reports it in place of "Latest installer failed."
                bundle = dataclasses.replace(paths, bundle_root=printer_root.parent / BUNDLE_ROOT_NAME)
                bundle.bundle_root.mkdir()

                def extract(_archive, extract_root):
                    staged = extract_root / BUNDLE_ROOT_NAME
                    staged.mkdir(parents=True)
                    (staged / "install.sh").write_text("#!/bin/sh\n", encoding="utf-8")

                with mock.patch.object(auto_update, "_download_archive",
                                       lambda _url, path, **_kw: path.write_bytes(b"x")), \
                        mock.patch.object(auto_update, "_verify_archive_checksum"), \
                        mock.patch.object(auto_update, "_extract_validated_archive", extract), \
                        mock.patch.object(auto_update, "_bundle_version", return_value=None), \
                        self.assertRaises(auto_update.AutoUpdateError) as raised:
                    auto_update.run_latest_installer(paths=bundle, archive_url="file:///bundle.tar.gz",
                                                     expected_checksum="a" * 64, urlopen=mock.Mock(), run=install,
                                                     environ={**env, auto_update.KIND_ENV: "automatic"})
                self.assertIn(message, outputs[-1])
                self.assertEqual(raised.exception.message, message)
                self.assertEqual(snapshot_tree(printer_root / "config"), before)
                self.assertFalse((printer_root / "config/vo_state.yaml").exists())

    def test_every_printers_stock_config_passes_the_shared_preflight(self):
        snapshots = [(firmware, None) for printer in self.manifest.printers for firmware in printer.firmware]
        for firmware, config in snapshots:
            with self.subTest(firmware=firmware, config=config):
                printer_root, paths, _ = self._fixture(firmware, source_variant="sync-reset")
                if config is not None:
                    shutil.rmtree(printer_root / "config/klipper-macros-qd")
                    shutil.copytree(REPO_ROOT / config, printer_root / "config", dirs_exist_ok=True)
                report = build_install_preflight_report(paths=paths, manifest=self.manifest)
                self.assertEqual((report.missing_files, report.missing_sections, report.missing_lines), ((), (), ()))

    def test_every_firmware_patches_each_of_its_stock_macro_files(self):
        # Those patches refuse an install whose macro file is missing, in place of a preflight check.
        # No patch changes bed_mesh.cfg, so nothing refuses an install without it.
        for printer in self.manifest.printers:
            for firmware in printer.firmware:
                macros = REPO_ROOT / "installer" / printer.stock_snapshot(firmware) / "config/klipper-macros-qd"
                names = (("gcode_macro.cfg",) if (macros / "gcode_macro.cfg").exists()
                         else ("filament.cfg", "kinematics.cfg", "start_end.cfg"))
                with self.subTest(printer=printer.id, firmware=firmware):
                    patched = {entry.file for entry in active_patch_entries(self.manifest, firmware)}
                    self.assertLessEqual({f"config/klipper-macros-qd/{name}" for name in names}, patched)

    def test_install_refuses_a_missing_stock_macro_file_that_its_patches_change(self):
        # The shared preflight doesn't name the macro files, which each firmware splits differently.
        for firmware, name in (("01.01.07.02", "start_end.cfg"), ("01.01.07.02", "kinematics.cfg"),
                               ("01.01.07.02", "filament.cfg"), ("q2-01.01.03.04", "gcode_macro.cfg")):
            with self.subTest(firmware=firmware, file=name):
                printer_root, paths, _ = self._fixture(firmware)
                (printer_root / "config/klipper-macros-qd" / name).unlink()
                before = snapshot_tree(printer_root / "config")

                with self.assertRaises(PreflightTargetsError) as raised:
                    self._run_install(paths)

                self.assertEqual({(item.file, item.reason) for item in raised.exception.report.patch_target_issues},
                                 {(f"config/klipper-macros-qd/{name}", "missing")})
                self.assertEqual(snapshot_tree(printer_root / "config"), before)

    def test_q2_install_uses_the_q2_baseline_and_uninstall_restores_it(self):
        for firmware in Q2_FIRMWARES:
            with self.subTest(firmware=firmware):
                self._check_q2_install_and_uninstall(firmware)

    def _check_q2_install_and_uninstall(self, firmware):
        # Every Q2 patch, guard and preflight check is the same on each Q2 firmware's stock files.
        printer_root, paths, stock_source = self._fixture(firmware)
        config = printer_root / "config"
        stock = {name: (config / name).read_bytes()
                 for name in ("printer.cfg", "timelapse.cfg", "klipper-macros-qd/gcode_macro.cfg")}
        printer_cfg = "printer.cfg"
        changed = {
            ("virtual_sdcard_on_error_gcode", printer_cfg, "virtual_sdcard", "on_error_gcode"):
                ("CANCEL_PRINT", "VO_CANCEL_PRINT_ON_ERROR"),
            ("hotend_fan_tachometer_poll_interval", printer_cfg, "heater_fan hotend_fan", "tachometer_poll_interval"):
                ("0.0005", "0.00075"),
            # The X/Y drivers are on the mainboard this fan cools, as on the Plus 5.
            ("board_fan_steppers", printer_cfg, "controller_fan board_fan", "stepper"):
                ("stepper_z,stepper_z1", "stepper_x,stepper_y,stepper_z,stepper_z1"),
            ("timelapse_take_frame_verbose", "timelapse.cfg", "gcode_macro TIMELAPSE_TAKE_FRAME", "variable_verbose"):
                ("True", "False"),
            # Probing travel at 500 mm/s lost no step on a Q2.
            ("z_tilt_speed", printer_cfg, "z_tilt", "speed"): ("150", "500"),
            ("bed_mesh_speed", printer_cfg, "bed_mesh", "speed"): ("100", "500"),
            # The top speed is the fastest X/Y travel in QIDI's Q2 macros, 500 mm/s in its PRINT_START.
            ("printer_max_velocity", printer_cfg, "printer", "max_velocity"): ("600", "500"),
        }
        # Homing and the Z retract stay QIDI's until measured on a Q2; so does the chamber limit.
        kept = {
            ("stepper_x", "homing_speed"): "50", ("stepper_y", "homing_speed"): "50",
            ("stepper_z", "homing_retract_dist"): "10.0",
            ("temperature_sensor Chamber_Thermal_Protection_Sensor", "max_temp"): "150",
        }
        if self.manifest.printer_for_firmware(firmware).id == "q2c":
            # The Q2C has no chamber heater, and no chamber sensor for the install to add.
            del kept[("temperature_sensor Chamber_Thermal_Protection_Sensor", "max_temp")]
            self.assertFalse(klipper_cfg.has_section((config / printer_cfg).read_text(encoding="utf-8"),
                                                     "temperature_sensor Chamber_Thermal_Protection_Sensor"))
        deleted = {
            "filament_switch_sensor": (printer_cfg, "filament_switch_sensor filament_switch_sensor"),
            "output_pin_beeper": (printer_cfg, "output_pin beeper"),
            "timelapse_test_stream_delay": ("timelapse.cfg", "gcode_macro TEST_STREAM_DELAY"),
            **{patch_id: ("klipper-macros-qd/gcode_macro.cfg", section) for patch_id, section in (
                ("gcode_macro_resume", "gcode_macro RESUME"),
                ("gcode_macro_cut_filament_1", "gcode_macro CUT_FILAMENT_1"),
                ("gcode_macro_move_to_trash", "gcode_macro MOVE_TO_TRASH"),
                ("gcode_macro_m106", "gcode_macro M106"),
                ("gcode_macro_homing_override", "homing_override"),
                ("gcode_macro_save_zoffset", "gcode_macro save_zoffset"),
                ("gcode_macro_set_zoffset", "gcode_macro set_zoffset"),
                ("gcode_macro_pause", "gcode_macro PAUSE"),
                ("gcode_macro_cancel_print", "gcode_macro CANCEL_PRINT"),
                ("gcode_macro_m107", "gcode_macro M107"),
                ("gcode_macro_m84", "gcode_macro M84"),
                ("gcode_macro_lazy_home_inner", "gcode_macro _lazy_home_inner"),
                ("gcode_macro_shaper_calibrate", "gcode_macro SHAPER_CALIBRATE"),
                ("gcode_macro_m603", "gcode_macro M603"),
                ("gcode_macro_m604", "gcode_macro M604"),
                ("gcode_macro_m204", "gcode_macro M204"),
            )},
        }

        def option(name, section, key):
            return klipper_cfg.resolve_unique_option((config / name).read_text(encoding="utf-8"), section, key).value

        result = self._run_install(paths)

        # Exactly these patches apply to the Q2; the camera test follows crowsnest_slowdown through uninstall.
        self.assertEqual({item.id: item.classification for item in result.patch_results},
                         {patch_id: "applied"
                          for patch_id in (*(key[0] for key in changed), "crowsnest_slowdown", *deleted)})
        for (patch_id, name, section, key), (_, desired) in changed.items():
            with self.subTest(installed=patch_id):
                self.assertEqual(option(name, section, key), desired)
        for (section, key), value in kept.items():
            with self.subTest(kept=(section, key)):
                self.assertEqual(option(printer_cfg, section, key), value)
        for patch_id, (name, section) in deleted.items():
            with self.subTest(deleted=patch_id):
                self.assertFalse(klipper_cfg.has_section((config / name).read_text(encoding="utf-8"), section))
        self.assertEqual(
            hashlib.sha256((paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes()).hexdigest(),
            DESIRED_HOMING_SHA256,
        )
        # homing.py is the only QIDI source patched; the Q2's own neopixel.py, box_extras.so and box_stepper.so are not.
        state = load_installed_state(config / "vo_state.yaml")
        self.assertEqual([entry.destination for entry in state.source_patches], ["klippy/extras/homing.py"])
        # No Q2 Box load has been traced, so no Box motion default is saved.
        self.assertNotRegex((config / "saved_variables.cfg").read_text(encoding="utf-8"),
                            r"(?m)^(vo|tltg)_box_\w+ =")
        # Every common file is installed on the Q2, as on the other printers.
        self.assertIn("switch_pin: !THR:PA1",
                      (config / "vo-macros/printer_profile.cfg").read_text(encoding="utf-8"))
        installed = set(os.listdir(config / "vo-macros"))
        common = {path.name for path in (REPO_ROOT / "installer" / self.manifest.managed_tree.source).iterdir()}
        self.assertEqual(common - installed, set())
        # The touchscreen's unload and load home only X and Y.
        for name, section in (("filament.cfg", "gcode_macro M603"), ("stock_compat.cfg", "gcode_macro M604")):
            with self.subTest(section=section):
                text = (config / "vo-macros" / name).read_text(encoding="utf-8")
                self.assertNotIn("_CG28", klipper_cfg.resolve_unique_section(text, section).text)
        self.assertLessEqual({"box_rfid.cfg", "box485_monitor.cfg", "macro_status.cfg", "spoolman.cfg",
                              "klipper_fixes.cfg", "klipper_health.cfg",
                              "box_watch.cfg", "box_filament_guard.cfg", "box_eject.cfg", "box_heater_refresh.cfg",
                              "save_variables_fast.cfg", "box_link_monitor.cfg", "box_mcu_temperature.cfg",
                              "box_circulation.cfg", "box_humidity.cfg", "box_runout_continue.cfg",
                              "box_heat.cfg", "shaketune.cfg", "resonance_sweep.cfg"}, installed)
        # QIDI's SHAPER_CALIBRATE, at an acceleration per Hz at which the sweeping test, with its 400 mm/s^2 on top,
        # stays within QIDI's max_accel.
        self.assertEqual(
            klipper_cfg.resolve_unique_section((config / "vo-macros/stock_compat.cfg").read_text(encoding="utf-8"),
                                               "gcode_macro SHAPER_CALIBRATE").text.split("\n\n")[0].splitlines()[1:],
            ["rename_existing: RESHAPER_CALIBRATE", "gcode:",
             "  # QIDI's own test, which runs where the sweeping test isn't installed, moves from a made-up position.",
             '  {% if printer["gcode_macro _vo_printer"].homing_positions_unknown %}',
             '    {action_raise_error("Home X, Y and Z first.")}',
             "  {% endif %}",
             "  RESHAPER_CALIBRATE FREQ_START=20 FREQ_END=150 ACCEL_PER_HZ=130 {rawparams}"])
        max_accel = float(klipper_cfg.option_value(stock["printer.cfg"].decode("utf-8"), "printer", "max_accel"))
        self.assertLessEqual(130 * 150 + 400, max_accel)

        run_uninstall(
            paths,
            self.manifest,
            self.compatibility,
            PlainReporter(io.StringIO()),
            input_stream=io.StringIO("Y\n"),
            urlopen=self._fixture_urlopen(printer_root),
        )
        for (patch_id, name, section, key), (expected, _) in changed.items():
            with self.subTest(uninstalled=patch_id):
                self.assertEqual(option(name, section, key), expected)
        for name, data in stock.items():
            with self.subTest(restored=name):
                restored = (config / name).read_bytes()
                self.assertEqual(restored.count(b"\n"), restored.count(b"\r\n"))
                self.assertEqual(_section_hashes(restored), _section_hashes(data))
        self.assertFalse((config / "vo-macros").exists())
        self.assertEqual((paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes(), stock_source)

    def test_q2_install_where_sudo_refuses_qidi_runs_every_privileged_step_through_the_second_account(self):
        printer_root, paths, _ = self._fixture("q2-01.01.03.04")
        # A system change records the boot it was made in.
        (printer_root / "boot-id").write_text("this-boot\n", encoding="utf-8")
        paths = dataclasses.replace(paths, boot_id_path_override=printer_root / "boot-id")
        system = fake_system_root()
        env = {**build_env(printer_root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats"),
               SYSTEM_ROOT_ENV: str(system)}
        host, direct, through = fake_host_run(system), [], []

        def run(command, **kwargs):
            command = list(command)
            if command[:4] == ["sudo", "-S", "-p", ""]:
                direct.append(command[4:])
                return subprocess.CompletedProcess(command, 1, stdout="", stderr="Sorry, user qidi may not run sudo.\n")
            if command[:3] == ["su", sudo.SECOND_ACCOUNT, "-c"]:
                inner = shlex.split(command[3])
                self.assertEqual(inner[:4], ["sudo", "-S", "-p", ""])
                # su reads the first line, sudo -S the second.
                password, again, rest = kwargs.get("input").split("\n")
                self.assertEqual((password, rest), (again, ""))
                through.append((inner[4:], password))
                if inner[4] == "systemd-run":
                    return subprocess.CompletedProcess(inner, 0, stdout="", stderr="")
                return host(inner, **kwargs)
            return host(command, **kwargs)

        mks = pwd.struct_passwd(("mks", "x", 1001, 111, "", "/home/mks", "/bin/bash"))
        reporter = PlainReporter(io.StringIO())
        urlopen = self._fixture_urlopen(printer_root)
        # The install holds the touchscreen app, which the host reports active, and so authenticates before its first
        # privileged step, as cli.py runs it.
        with mock.patch.object(sudo, "_through", None), \
                mock.patch.object(sudo, "pwd", mock.Mock(getpwnam={"mks": mks}.__getitem__)), \
                install_screen.held(paths=paths, reporter=reporter, environ=env, run=run, urlopen=urlopen,
                                    draw=lambda *args, **kwargs: True, progress_screen=False):
            run_install(paths, self.manifest, reporter, input_stream=io.StringIO("yes\nno\nno\n"), urlopen=urlopen,
                        environ=env, run=run)

        # sudo is asked once, refuses, and every privileged step goes through su with QIDI's default for mks, as no
        # override is set: the hold's first and last, and the host steps between.
        self.assertEqual(direct, [["-k", "-v"]])
        commands = [command[:2] for command, _ in through]
        self.assertEqual(commands[:3], [["-k", "-v"], ["systemd-run", f"--unit={install_screen.WATCHER_UNIT_PREFIX}{os.getpid()}"],
                                        ["systemctl", "stop"]])
        self.assertEqual(commands[-1], ["systemctl", "start"])
        self.assertEqual({password for _, password in through}, {"makerbase"})
        self.assertIn((["systemctl", "daemon-reload"], "makerbase"), through)
        self.assertTrue(load_installed_state(paths.config_root / "vo_state.yaml").system_ledger)

    def test_q2_install_refuses_a_stock_macro_that_differs_from_qidis(self):
        for section in ("gcode_macro RESUME", "gcode_macro CUT_FILAMENT_1", "gcode_macro MOVE_TO_TRASH",
                        "gcode_macro M106", "homing_override", "gcode_macro save_zoffset", "gcode_macro set_zoffset"):
            with self.subTest(section=section):
                printer_root, paths, _ = self._fixture("q2-01.01.03.04")
                macros = printer_root / "config/klipper-macros-qd/gcode_macro.cfg"
                text = macros.read_text(encoding="utf-8")
                body = klipper_cfg.resolve_unique_section(text, section).text
                macros.write_text(text.replace(body, body.replace("gcode:", "Gcode:", 1), 1), encoding="utf-8")
                before = snapshot_tree(printer_root / "config")

                with self.assertRaises(PreflightTargetsError) as raised:
                    self._run_install(paths)

                self.assertEqual([(item.section, item.reason) for item in raised.exception.report.patch_target_issues],
                                 [(section, "user_modified")])
                self.assertEqual(snapshot_tree(printer_root / "config"), before)

    def test_q2_install_keeps_a_hotend_fan_the_operator_rewired_or_moved(self):
        # Issue #827: a 2510 or 3010 hotend fan swap drops the tachometer lines or moves [heater_fan hotend_fan] to
        # an include. The tachometer patch is kept as user-modified, and the rest of the install goes on.
        patch_id = "hotend_fan_tachometer_poll_interval"
        section = "heater_fan hotend_fan"
        fan_mod = "[heater_fan hotend_fan]\npin: THR:PA11\nheater: extruder\nheater_temp: 50.0\n"

        def no_tachometer(config: Path) -> None:
            cfg = config / "printer.cfg"
            text = cfg.read_text(encoding="utf-8")
            body = klipper_cfg.resolve_unique_section(text, section).text
            kept = "".join(line for line in body.splitlines(keepends=True) if not line.startswith("tachometer_"))
            cfg.write_text(text.replace(body, kept, 1), encoding="utf-8")

        def moved_to_include(config: Path) -> None:
            cfg = config / "printer.cfg"
            text = cfg.read_text(encoding="utf-8")
            body = klipper_cfg.resolve_unique_section(text, section).text
            cfg.write_text(text.replace(body, "[include fan_mod.cfg]\n\n", 1), encoding="utf-8")
            (config / "fan_mod.cfg").write_text(fan_mod, encoding="utf-8")

        for firmware in Q2_FIRMWARES:
            for name, modify, after_install, shown in (
                ("no tachometer", no_tachometer, False, "(not set)"),
                ("moved to include", moved_to_include, False, "(section not in this file)"),
                ("moved after an earlier install", moved_to_include, True, "(section not in this file)"),
            ):
                with self.subTest(firmware=firmware, case=name):
                    printer_root, paths, _ = self._fixture(firmware)
                    config = printer_root / "config"
                    if after_install:
                        self._run_install(paths)
                    modify(config)
                    fan_text = {path.name: path.read_text(encoding="utf-8") for path in (config / "printer.cfg",
                                                                                          config / "fan_mod.cfg")
                                if path.exists()}

                    output = io.StringIO()
                    run_install(paths, self.manifest, PlainReporter(output),
                                urlopen=moonraker_urlopen(saved_variables_path=config / "saved_variables.cfg"))

                    text = (config / "printer.cfg").read_text(encoding="utf-8")
                    if klipper_cfg.has_section(text, section):
                        self.assertEqual(klipper_cfg.resolve_unique_section(text, section).text,
                                         klipper_cfg.resolve_unique_section(fan_text["printer.cfg"], section).text)
                    if "fan_mod.cfg" in fan_text:
                        self.assertEqual((config / "fan_mod.cfg").read_text(encoding="utf-8"), fan_mod)
                    self.assertEqual(klipper_cfg.option_value(text, "controller_fan board_fan", "stepper"),
                                     "stepper_x,stepper_y,stepper_z,stepper_z1")
                    ledger = {entry.id: entry for entry in
                              load_installed_state(paths.config_root / "vo_state.yaml").patch_ledger}
                    self.assertEqual(ledger[patch_id].install_result, "user_modified")
                    self.assertEqual(ledger[patch_id].expected, "0.0005")
                    self.assertIn(f"{patch_id} | config/printer.cfg | [{section}] | tachometer_poll_interval | {shown}",
                                  output.getvalue())

                    run_uninstall(paths, self.manifest, self.compatibility, PlainReporter(io.StringIO()),
                                  input_stream=io.StringIO("Y\n"), urlopen=self._fixture_urlopen(printer_root))
                    text = (config / "printer.cfg").read_text(encoding="utf-8")
                    if "fan_mod.cfg" in fan_text:
                        self.assertFalse(klipper_cfg.has_section(text, section))
                        self.assertEqual((config / "fan_mod.cfg").read_text(encoding="utf-8"), fan_mod)
                    else:
                        self.assertEqual(klipper_cfg.resolve_unique_section(text, section).text,
                                         klipper_cfg.resolve_unique_section(fan_text["printer.cfg"], section).text)
                    self.assertEqual(klipper_cfg.option_value(text, "controller_fan board_fan", "stepper"),
                                     "stepper_z,stepper_z1")

    def test_plus5_update_replaces_earlier_release_values_and_uninstall_restores_the_originals(self):
        firmware = "01.01.02.01"
        printer_root, paths, _ = self._fixture(firmware, source_variant="sync-reset")
        cfg = printer_root / "config/printer.cfg"
        # The earlier release's 565 mm/s probing travel and error macro name, and an operator's own top speed
        # above 450.
        text = cfg.read_text(encoding="utf-8")
        for section in ("z_tilt", "bed_mesh"):
            text = klipper_cfg.set_option_value(text, section, "speed", "565")
        text = klipper_cfg.set_option_value(text, "virtual_sdcard", "on_error_gcode", "OPTIMIZED_CANCEL_PRINT_ON_ERROR")
        cfg.write_text(klipper_cfg.set_option_value(text, "printer", "max_velocity", "500"), encoding="utf-8")
        write_installed_state(
            printer_root / "config/vo_state.yaml",
            InstalledState(
                schema_version=1,
                package_id="qidi-max4-optimized",
                package_version=self.manifest.package.version,
                runtime_firmware=firmware,
                backup_label="prior-install",
                installed_at="2026-11-12T00:00:00Z",
                managed_tree=ManagedTreeState("config/vo-macros", ()),
                patch_ledger=(
                    *(PatchLedgerEntry(f"{section}_speed", "config/printer.cfg", section, "speed", "150", "565",
                                       "applied")
                      for section in ("z_tilt", "bed_mesh")),
                    PatchLedgerEntry("virtual_sdcard_on_error_gcode", "config/printer.cfg", "virtual_sdcard",
                                     "on_error_gcode", "CANCEL_PRINT", "OPTIMIZED_CANCEL_PRINT_ON_ERROR", "applied"),
                ),
            ),
        )

        self._run_install(paths)
        self._assert_speeds(printer_root, max_velocity="450", bed_mesh="450", z_tilt="450")
        self.assertEqual(self._on_error_gcode(printer_root), "VO_CANCEL_PRINT_ON_ERROR")

        run_uninstall(
            paths,
            self.manifest,
            self.compatibility,
            PlainReporter(io.StringIO()),
            input_stream=io.StringIO("Y\n"),
            urlopen=self._fixture_urlopen(printer_root),
        )
        self._assert_speeds(printer_root, max_velocity="500", bed_mesh="150", z_tilt="150")
        self.assertEqual(self._on_error_gcode(printer_root), "CANCEL_PRINT")

    def _on_error_gcode(self, printer_root):
        text = (printer_root / "config/printer.cfg").read_text(encoding="utf-8")
        return klipper_cfg.resolve_unique_option(text, "virtual_sdcard", "on_error_gcode").value

    def test_q2_probing_speeds_above_500_are_lowered_and_uninstall_puts_them_back(self):
        for high, low in (("z_tilt", "bed_mesh"), ("bed_mesh", "z_tilt")):
            with self.subTest(high=high):
                printer_root, paths, _ = self._fixture("q2-01.01.03.04")
                cfg = printer_root / "config/printer.cfg"
                text = klipper_cfg.set_option_value(cfg.read_text(encoding="utf-8"), high, "speed", "501")
                cfg.write_text(klipper_cfg.set_option_value(text, low, "speed", "300"), encoding="utf-8")
                self._run_install(paths)
                self._assert_speeds(printer_root, max_velocity="500", **{high: "500", low: "300"})
                run_uninstall(paths, self.manifest, self.compatibility, PlainReporter(io.StringIO()),
                              input_stream=io.StringIO("Y\n"), urlopen=self._fixture_urlopen(printer_root))
                self._assert_speeds(printer_root, max_velocity="600", **{high: "501", low: "300"})

    def test_camera_slows_down_unwatched_and_uninstall_takes_only_valve_oils_flag_out(self):
        # The camera's idle capture costs the USB driver 10 to 17% of a core; --slowdown is the one setting added to a
        # QIDI config that doesn't have it, so uninstall removes the option rather than restoring a value.
        firmwares = sorted({firmware for printer in self.manifest.printers for firmware in printer.firmware})
        patch = next(patch for patch in self.manifest.patches.set_options if patch.id == "crowsnest_slowdown")
        self.assertEqual({firmware for variant in patch.variants for firmware in variant.firmwares}, set(firmwares))
        for firmware in firmwares:
            with self.subTest(firmware=firmware):
                plus5 = self.manifest.printer_for_firmware(firmware).id == "plus5"
                printer_root, paths, _ = self._fixture(firmware, source_variant="sync-reset" if plus5 else "standard")
                conf = printer_root / "config/crowsnest.conf"
                stock = conf.read_bytes()
                self._run_install(paths)
                text = conf.read_text(encoding="utf-8")
                self.assertEqual(klipper_cfg.resolve_unique_option(text, "cam 1", "custom_flags").value, "--slowdown")
                self._run_install(paths)
                self.assertEqual(conf.read_text(encoding="utf-8"), text)
                run_uninstall(paths, self.manifest, self.compatibility, PlainReporter(io.StringIO()),
                              input_stream=io.StringIO("Y\n"), urlopen=self._fixture_urlopen(printer_root))
                self.assertEqual(conf.read_bytes(), stock)

        # The operator's own flags stay, through install and uninstall, and so does a flag changed after install.
        printer_root, paths, _ = self._fixture(firmwares[-1])
        conf = printer_root / "config/crowsnest.conf"
        conf.write_text(klipper_cfg.set_option_value(conf.read_text(encoding="utf-8"), "cam 1", "custom_flags",
                                                     "--drop-same-frames=30", add_missing=True), encoding="utf-8")
        self._run_install(paths)
        self.assertEqual(klipper_cfg.resolve_unique_option(conf.read_text(encoding="utf-8"), "cam 1",
                                                           "custom_flags").value, "--drop-same-frames=30")
        printer_root, paths, _ = self._fixture(firmwares[-1])
        conf = printer_root / "config/crowsnest.conf"
        self._run_install(paths)
        conf.write_text(klipper_cfg.set_option_value(conf.read_text(encoding="utf-8"), "cam 1", "custom_flags",
                                                     "--slowdown --drop-same-frames=30"), encoding="utf-8")
        run_uninstall(paths, self.manifest, self.compatibility, PlainReporter(io.StringIO()),
                      input_stream=io.StringIO("Y\n"), urlopen=self._fixture_urlopen(printer_root))
        self.assertEqual(klipper_cfg.resolve_unique_option(conf.read_text(encoding="utf-8"), "cam 1",
                                                           "custom_flags").value, "--slowdown --drop-same-frames=30")

        # package.yaml's placeholder for an absent option is never taken for an option that is there holding that
        # text: install stops before writing rather than reading it as absent and adding a second custom_flags.
        printer_root, paths, _ = self._fixture(firmwares[-1])
        conf = printer_root / "config/crowsnest.conf"
        conf.write_text(klipper_cfg.set_option_value(conf.read_text(encoding="utf-8"), "cam 1", "custom_flags",
                                                     "--placeholder", add_missing=True)
                        .replace("custom_flags: --placeholder", "custom_flags: __VO_OPTION_ABSENT__"), encoding="utf-8")
        before = conf.read_bytes()
        with self.assertRaises(errors.PreflightTargetsError) as raised:
            self._run_install(paths)
        self.assertEqual([issue.reason for issue in raised.exception.report.patch_target_issues], ["reserved"])
        self.assertEqual(conf.read_bytes(), before)

    def test_install_leaves_extra_modules_readable_by_klipper(self):
        # Klipper may run as another user than the installer.
        printer_root, paths, _ = self._fixture("01.01.07.01", source_variant="sync-reset")
        modules = [
            paths.managed_klipper_root / module.destination
            for module in self.manifest.install.extra_modules
        ]
        self._run_install(paths)
        for module in modules:
            self.assertEqual(module.stat().st_mode & 0o777, 0o644, module.name)

        # Earlier installs left new modules 0600; the next install repairs them.
        for module in modules:
            module.chmod(0o600)
        self._run_install(paths)
        for module in modules:
            self.assertEqual(module.stat().st_mode & 0o777, 0o644, module.name)

    def test_installs_end_with_klipper_running_what_they_installed(self):
        printer_root, paths, _ = self._fixture("01.01.02.01", source_variant="sync-reset")
        fake = self._fixture_urlopen(printer_root)
        restarts = []

        def urlopen(request, timeout=0):
            if "/machine/services/restart" in getattr(request, "full_url", str(request)):
                restarts.append(request)
            return fake(request, timeout=timeout)

        def install():
            run_install(paths, self.manifest, PlainReporter(io.StringIO()), urlopen=urlopen)

        # Every install ends with Klipper restarted, without asking.
        install()
        self.assertEqual(len(restarts), 1)
        install()
        self.assertEqual(len(restarts), 2)

        # Klipper keeps an imported module until its process ends, so its own RESTART isn't enough.
        module = self.manifest.install.extra_modules[0]
        installed = paths.managed_klipper_root / module.destination
        installed.write_bytes(b"# an earlier release's module\n")
        install()
        self.assertEqual(len(restarts), 3)
        self.assertEqual(installed.read_bytes(), (REPO_ROOT / "installer" / module.source).read_bytes())
        self.assertFalse(paths.restart_marker_path.exists())

    def test_install_initializes_absent_release_defaults_and_preserves_operator_values(self):
        # An operator's 0 retention, or a Box motion setting reset to QIDI's value (None), is a choice, also when an
        # earlier release saved it under its tltg_ name, which Klipper copies to the vo_ name once it restarts.
        for prefix, existing in (("vo", None), ("vo", "0"), ("tltg", "0")):
            with self.subTest(prefix=prefix, existing=existing):
                printer_root, paths, _ = self._fixture("01.01.06.03")
                saved_variables_path = printer_root / "config/saved_variables.cfg"
                if existing is not None:
                    text = saved_variables_path.read_text(encoding="utf-8")
                    saved_variables_path.write_text(
                        text
                        + f"{prefix}_keep_loaded_between_prints = {existing}\n"
                        + f"{prefix}_box_load_approach_speed = None\n",
                        encoding="utf-8",
                    )

                self._run_install(paths)

                saved_variables = saved_variables_path.read_text(encoding="utf-8")
                self.assertEqual(
                    klipper_cfg.resolve_unique_option(
                        saved_variables,
                        "Variables",
                        f"{prefix}_keep_loaded_between_prints",
                    ).value,
                    existing or "1",
                )
                for name, value in box_enablement.BOX_MOTION_DEFAULTS.items():
                    if existing is None:
                        self.assertEqual(
                            klipper_cfg.resolve_unique_option(saved_variables, "Variables", name).value,
                            value,
                        )
                    elif not (prefix == "vo" and name == "vo_box_load_approach_speed"):
                        self.assertNotIn(f"{name} =", saved_variables)
                if prefix == "tltg":
                    self.assertNotIn("vo_keep_loaded_between_prints =", saved_variables)

    def test_install_updates_box_motion_left_at_earlier_defaults(self):
        # The load pair, the extruder pull-back, and the approach speed are still at earlier defaults; the
        # operator changed one unload speed.
        printer_root, paths, _ = self._fixture("01.01.06.03")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_variables_path.write_text(
            saved_variables_path.read_text(encoding="utf-8")
            + "vo_box_load_fast_speed_1 = 120\n"
            + "vo_box_load_fast_speed_2 = 100\n"
            + "vo_box_unload_speed_1 = 115\n"
            + "vo_box_unload_speed_2 = 90\n"
            + "vo_box_unload_extruder_length = 50\n"
            + "vo_box_load_approach_speed = 15\n",
            encoding="utf-8",
        )

        self._run_install(paths)

        saved_variables = saved_variables_path.read_text(encoding="utf-8")
        for name, value in (
            ("vo_box_load_fast_speed_1", "85"),
            ("vo_box_load_fast_speed_2", "65"),
            ("vo_box_unload_speed_1", "115"),
            ("vo_box_unload_speed_2", "90"),
            ("vo_box_unload_extruder_length", "55"),
            ("vo_box_load_approach_speed", "25"),
        ):
            self.assertEqual(klipper_cfg.resolve_unique_option(saved_variables, "Variables", name).value, value)
        self.assertNotIn("vo_box_load_fast_length =", saved_variables)

    def test_saved_variable_repair_on_unlisted_firmware_leaves_a_q2_box_at_qidis_motion(self):
        # The hourly repair also runs after a firmware update to a version this release doesn't list. The Q2, whose
        # package carries a Box line of its own with its own QIDI Box modules, is told by its SOC file name, or without
        # a readable firmware manifest by the firmware recorded at install; the other printers get the Max 4's values.
        cases = (
            ('{"SOC": {"file": "QD_Q2_SOC_01.01.04.01_Release_NA", "version": "01.01.04.01"}}', None, None),
            ('{"SOC": {"file": "QD_PLUS5_SOC_01.01.09.99_Release_NA", "version": "01.01.09.99"}}', None, "950"),
            ("{not json", None, "950"),
            ("{not json", "01.01.02.02", "950"),
            ("{not json", "q2-01.01.03.04", None),
        )
        for manifest_text, recorded, fast_length in cases:
            with self.subTest(manifest=manifest_text, recorded=recorded):
                printer_root, paths, _ = self._fixture("01.01.06.03")
                (printer_root / "firmware_manifest.json").write_text(manifest_text, encoding="utf-8")
                if recorded is not None:
                    write_installed_state(printer_root / self.manifest.state_file, InstalledState(
                        schema_version=1, package_id=self.manifest.package.id,
                        package_version=self.manifest.package.version, runtime_firmware=recorded,
                        backup_label="prior-install", installed_at="2026-11-12T00:00:00Z",
                        managed_tree=ManagedTreeState("config/vo-macros", ()), patch_ledger=()))

                box_enablement.maybe_repair_saved_variables(
                    paths=paths, reporter=PlainReporter(io.StringIO()), urlopen=self._fixture_urlopen(printer_root))

                saved_variables = (printer_root / "config/saved_variables.cfg").read_text(encoding="utf-8")
                if fast_length is None:
                    self.assertNotRegex(saved_variables, r"(?m)^(vo|tltg)_box_\w+ =")
                else:
                    self.assertEqual(klipper_cfg.resolve_unique_option(
                        saved_variables, "Variables", "vo_box_load_fast_length").value, fast_length)

    def test_noninteractive_box_reconciliation_adds_missing_mappings_without_replacing_existing_ones(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_variables_path.write_text(
            "[Variables]\n"
            "box_count = 2\n"
            "enable_box = 1\n"
            "value_t0 = 'slot0'\n"
            "value_t1 = 'slot3'\n"
            "value_t2 = 'slot2'\n"
            "value_t3 = 'slot3'\n",
            encoding="utf-8",
        )

        self._run_install(paths)

        saved_variables = saved_variables_path.read_text(encoding="utf-8")
        self.assertEqual(
            klipper_cfg.resolve_unique_option(
                saved_variables, "Variables", "value_t1"
            ).value,
            "'slot3'",
        )
        for tool in range(4, 8):
            self.assertEqual(
                klipper_cfg.resolve_unique_option(
                    saved_variables, "Variables", f"value_t{tool}"
                ).value,
                f"'slot{tool}'",
            )
        self.assertNotIn(
            "value_t",
            (paths.config_root / "vo_state.yaml").read_text(
                encoding="utf-8"
            ),
        )

        saved_variables_path.write_text(
            klipper_cfg.set_option_value(saved_variables, "Variables", "box_count", "3"),
            encoding="utf-8",
        )
        reporter = PlainReporter(io.StringIO())
        urlopen = self._fixture_urlopen(printer_root)
        self.assertTrue(maybe_reconcile_tool_slots_after_box_count_change(
            paths=paths, reporter=reporter, urlopen=urlopen
        ))
        reconciled = saved_variables_path.read_text(encoding="utf-8")
        for tool in range(12):
            self.assertEqual(
                klipper_cfg.resolve_unique_option(
                    reconciled, "Variables", f"value_t{tool}"
                ).value,
                "'slot3'" if tool == 1 else f"'slot{tool}'",
            )
        self.assertFalse(maybe_reconcile_tool_slots_after_box_count_change(
            paths=paths, reporter=reporter, urlopen=urlopen
        ))
        self.assertEqual(saved_variables_path.read_text(encoding="utf-8"), reconciled)

    def test_a_new_install_turns_box_support_on_and_later_installs_leave_it_and_mappings_as_set(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_variables_path.write_text(
            "[Variables]\nbox_count = 1\nenable_box = 0\nvalue_t1 = 'slot2'\n", encoding="utf-8"
        )

        def option(name):
            return klipper_cfg.resolve_unique_option(
                saved_variables_path.read_text(encoding="utf-8"), "Variables", name
            ).value

        self._run_install(paths)
        self.assertEqual(option("enable_box"), "1")
        self.assertEqual(option("value_t1"), "'slot2'")  # a mapping that doesn't line up isn't touched or asked about

        # The operator turns it off for external spools; the next install leaves it so.
        saved_variables_path.write_text(
            saved_variables_path.read_text(encoding="utf-8").replace("enable_box = 1", "enable_box = 0"),
            encoding="utf-8",
        )
        self._run_install(paths)
        self.assertEqual(option("enable_box"), "0")
        self.assertEqual(option("value_t1"), "'slot2'")

    def test_flow_controller_box_detection_does_not_require_box_extras(self):
        printer_root, paths, _ = self._fixture("01.01.07.01", source_variant="sync-reset")
        (printer_root / "config/box.cfg").write_text("# [include box1.cfg]\n", encoding="utf-8")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_variables_path.write_text("[Variables]\nbox_count = 1\nenable_box = 0\n", encoding="utf-8")
        flow = {"T_MANAGER": {}}
        cases = (
            ("rs485_box", {"gcode": {"commands": flow}, "multi_color_controller": {"box_count": 0}, "box485": {"box_count": 1}}, True),
            ("usb_box", {"gcode": {"commands": flow}, "multi_color_controller": {"box_count": 2}, "box485": {"box_count": 0}}, True),
            ("no_box", {"gcode": {"commands": flow}, "multi_color_controller": {"box_count": 0}, "box485": {"box_count": 0}}, False),
            ("legacy_without_flow", {"gcode": {"commands": {}}, "multi_color_controller": {"box_count": 2}}, False),
        )
        for name, box_status, available in cases:
            with self.subTest(name=name):
                urlopen = moonraker_urlopen(saved_variables_path=saved_variables_path, box_status=box_status)
                opportunity = detect_box_enablement_opportunity(paths, urlopen=urlopen)
                self.assertEqual(opportunity is not None, available)

    def test_missing_mapping_recheck_preserves_new_nonempty_choice(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_variables_path.write_text(
            "[Variables]\nbox_count = 1\nenable_box = 1\n",
            encoding="utf-8",
        )
        base_urlopen = self._fixture_urlopen(printer_root)
        object_queries = 0
        gcode_scripts = []

        def urlopen(request, timeout=0):
            nonlocal object_queries
            url = getattr(request, "full_url", str(request))
            if "printer/objects/query?save_variables" in url:
                object_queries += 1
                if object_queries == 2:
                    saved_variables_path.write_text(
                        saved_variables_path.read_text(encoding="utf-8")
                        + "value_t0 = 'operator-choice'\n",
                        encoding="utf-8",
                    )
            if "/printer/gcode/script" in url:
                gcode_scripts.append(json.loads(request.data.decode("utf-8"))["script"])
            return base_urlopen(request, timeout=timeout)

        self.assertTrue(
            maybe_write_required_tool_slot_variables(
                paths=paths, reporter=PlainReporter(io.StringIO()), urlopen=urlopen
            )
        )
        self.assertFalse(any("VARIABLE=value_t0" in script for script in gcode_scripts))
        self.assertEqual(
            klipper_cfg.resolve_unique_option(
                saved_variables_path.read_text(encoding="utf-8"), "Variables", "value_t0"
            ).value,
            "'operator-choice'",
        )

    def test_saved_values_klipper_lost_fail_their_install_and_the_next_run_reports_them(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_variables_path.write_text(
            "[Variables]\nbox_count = 1\nenable_box = 0\nvalue_t0 = 'custom0'\n",
            encoding="utf-8",
        )
        base_urlopen = self._fixture_urlopen(printer_root)

        def urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            response = base_urlopen(request, timeout=timeout)
            if url.endswith("/machine/services/restart"):
                saved_variables_path.write_text(
                    saved_variables_path.read_text(encoding="utf-8").replace(
                        "enable_box = 1", "enable_box = 0"
                    ),
                    encoding="utf-8",
                )
            return response

        with self.assertRaises(SavedVariablePersistenceError):
            run_install(
                paths,
                self.manifest,
                PlainReporter(io.StringIO()),
                input_stream=io.StringIO("Y\nN\n"),
                urlopen=urlopen,
            )

        marker_path = saved_variable_verify_marker_path(paths)
        expected_marker = json.loads(marker_path.read_text(encoding="utf-8"))
        self.assertEqual(expected_marker["schema_version"], 1)
        self.assertEqual(expected_marker["values"]["enable_box"], "1")
        self.assertTrue(
            (paths.managed_klipper_root / "klippy/extras/homing.py").is_file()
        )

        # A dry run leaves the check for a run that changes something.
        marker_bytes = marker_path.read_bytes()
        run_install(
            paths,
            self.manifest,
            PlainReporter(io.StringIO()),
            dry_run=True,
            urlopen=self._fixture_urlopen(printer_root),
        )
        self.assertEqual(marker_path.read_bytes(), marker_bytes)

        with mock.patch(
            "installer.runtime.uninstall.atomic_delete", side_effect=OSError("marker delete failed")
        ):
            with self.assertRaises(OSError):
                run_uninstall(
                    paths,
                    self.manifest,
                    self.compatibility,
                    PlainReporter(io.StringIO()),
                    input_stream=io.StringIO("Y\n"),
                    urlopen=self._fixture_urlopen(printer_root),
                )
        self.assertEqual(marker_path.read_bytes(), marker_bytes)
        self.assertTrue((printer_root / "config/vo_state.yaml").exists())

        # The next install says the values changed, which the operator may have done since, and goes on.
        output = io.StringIO()
        run_install(
            paths,
            self.manifest,
            PlainReporter(output),
            input_stream=io.StringIO("Y\nN\n"),
            urlopen=self._fixture_urlopen(printer_root),
        )
        self.assertIn(messages.SAVED_VARIABLES_CHANGED_SINCE_INSTALL, output.getvalue())
        self.assertFalse(marker_path.exists())

        run_uninstall(
            paths,
            self.manifest,
            self.compatibility,
            PlainReporter(io.StringIO()),
            input_stream=io.StringIO("Y\n"),
            urlopen=self._fixture_urlopen(printer_root),
        )
        self.assertFalse(marker_path.exists())
        self.assertFalse((printer_root / "config/vo_state.yaml").exists())

        self._run_install_with_urlopen(paths, self._fixture_urlopen(printer_root))
        self.assertTrue((printer_root / "config/vo_state.yaml").exists())

        saved_variables = saved_variables_path.read_text(encoding="utf-8")
        self.assertEqual(
            klipper_cfg.resolve_unique_option(saved_variables, "Variables", "value_t0").value,
            "'custom0'",
        )
        self.assertEqual(
            klipper_cfg.resolve_unique_option(
                saved_variables, "Variables", "vo_keep_loaded_between_prints"
            ).value,
            "1",
        )
        for tool in range(1, 4):
            self.assertEqual(
                klipper_cfg.resolve_unique_option(
                    saved_variables, "Variables", f"value_t{tool}"
                ).value,
                f"'slot{tool}'",
            )

    def test_saved_variable_write_failure_stops_install_without_file_fallback(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        before = saved_variables_path.read_bytes()
        base_urlopen = self._fixture_urlopen(printer_root)

        def failing_urlopen(request, timeout=0):
            if "/printer/gcode/script" in getattr(request, "full_url", str(request)):
                raise OSError("Moonraker unavailable")
            return base_urlopen(request, timeout=timeout)

        with self.assertRaises(SavedVariablePersistenceError) as raised:
            self._run_install_with_urlopen(paths, failing_urlopen)
        self.assertEqual(saved_variables_path.read_bytes(), before)
        # Nothing was written before the saved variables failed, which the USB installer's screen tells the operator.
        self.assertEqual(raised.exception.install_outcome, errors.OUTCOME_UNCHANGED)

        # A failure after the state is written, as in the boot logo, leaves Valve Oil installed and says so.
        with mock.patch("installer.runtime.runner.boot_logo.install", side_effect=InstallerError("logo")), \
                self.assertRaises(InstallerError) as raised:
            self._run_install_with_urlopen(paths, self._fixture_urlopen(printer_root))
        self.assertEqual(raised.exception.install_outcome, errors.OUTCOME_INSTALLED)
        self.assertTrue((printer_root / self.manifest.state_file).is_file())

    def test_saved_variable_queued_behind_klipper_startup_is_waited_for(self):
        # QIDI's start-up Box check holds Klipper's G-code queue: Moonraker takes SAVE_VARIABLE but doesn't reply,
        # and Klipper runs it once the check ends, or, when it never ends, not within the wait.
        for busy_seconds, completes in ((150, True), (None, False)):
            with self.subTest(busy_seconds=busy_seconds):
                printer_root, paths, _ = self._fixture("01.01.06.03")
                saved_variables_path = printer_root / "config/saved_variables.cfg"
                before = saved_variables_path.read_bytes()
                base_urlopen = self._fixture_urlopen(printer_root)
                now = [0.0]
                queued, scripts = [], []

                def busy():
                    return busy_seconds is None or now[0] < busy_seconds

                def urlopen(request, timeout=0):
                    url = getattr(request, "full_url", str(request))
                    if "/printer/gcode/script" in url:
                        scripts.append(json.loads(request.data.decode("utf-8"))["script"])
                        if busy():
                            queued.append(request)
                            now[0] += timeout
                            raise socket.timeout("timed out")
                    elif not busy():
                        while queued:
                            base_urlopen(queued.pop(0), timeout=timeout)
                    return base_urlopen(request, timeout=timeout)

                def sleep(seconds):
                    now[0] += seconds

                clock = types.SimpleNamespace(monotonic=lambda: now[0], sleep=sleep)
                with mock.patch.object(box_enablement, "time", clock):
                    if completes:
                        self._run_install_with_urlopen(paths, urlopen)
                        self.assertFalse(queued)
                        self.assertEqual(
                            klipper_cfg.resolve_unique_option(
                                saved_variables_path.read_text(encoding="utf-8"),
                                "Variables",
                                "vo_keep_loaded_between_prints",
                            ).value,
                            "1",
                        )
                    else:
                        with self.assertRaises(SavedVariablePersistenceError):
                            self._run_install_with_urlopen(paths, urlopen)
                        self.assertEqual(saved_variables_path.read_bytes(), before)
                        self.assertEqual(len(scripts), 1)
                # A queued command is never sent again.
                self.assertEqual(len(scripts), len(set(scripts)))

    def test_install_repairs_klipper_halted_on_a_config_error(self):
        # Klipper halts on a config error, so it has no print state or saved variables until it restarts. Only a
        # printer with Valve Oil installed is repaired: its own files may be what halted it.
        for case in ("new_install", "starts", "stays_halted"):
            with self.subTest(case=case):
                printer_root, paths, _ = self._fixture("01.01.06.03")
                saved_variables_path = printer_root / "config/saved_variables.cfg"
                base_urlopen = self._fixture_urlopen(printer_root)
                state_path = printer_root / "config/vo_state.yaml"
                helper = paths.managed_klipper_root / "klippy/extras/vo_probe_test.py"
                if case != "new_install":
                    self._run_install_with_urlopen(paths, base_urlopen)
                    # The missing helper is the config error that halted Klipper.
                    helper.unlink()
                    box_enablement.write_saved_variable_verify_marker(paths, {"vo_keep_loaded_between_prints": "1"})
                    saved_variables_path.write_text(
                        saved_variables_path.read_text(encoding="utf-8") + "vo_keep_loaded_between_prints = 1\n",
                        encoding="utf-8",
                    )
                state_before = state_path.read_bytes() if state_path.exists() else None
                klipper = {"halted": True, "restarts": 0, "stray": False}

                def urlopen(request, timeout=0):
                    url = getattr(request, "full_url", str(request))
                    if klipper["stray"] and "/printer/info" in url:
                        # While Klipper starts, QIDI's Moonraker can answer with a late reply to another request.
                        klipper["stray"] = False
                        return _JsonResponse({"result": {"eventtime": 1.0, "status": {"print_stats": {}}}})
                    if "/machine/services/restart" in url:
                        klipper["restarts"] += 1
                        klipper["halted"] = case == "stays_halted"
                        klipper["stray"] = True
                    elif klipper["halted"]:
                        if "/printer/info" in url:
                            return _JsonResponse({"result": {"state": "error", "process_id": 100 + klipper["restarts"],
                                                             "state_message": "Unable to load vo_probe_test"}})
                        if "save_variables" in url or "/printer/gcode/script" in url:
                            raise AssertionError("saved variables used while Klipper is halted")
                        if "print_stats" in url:
                            return _JsonResponse({"result": {"status": {"print_stats": {}}}})
                    return base_urlopen(request, timeout=timeout)

                def without_sleeps():
                    """Klipper's restarts are waited for without real sleeps."""
                    stack = contextlib.ExitStack()
                    for name in ("restart_pending", "restart_klipper_service"):
                        stack.enter_context(mock.patch(f"installer.runtime.runner.{name}", functools.partial(
                            getattr(process_restart, name), sleep=lambda _seconds: None)))
                    return stack

                with without_sleeps():
                    if case == "starts":
                        self._run_install_with_urlopen(paths, urlopen)
                    else:
                        with self.assertRaises(InstallerError) as raised:
                            self._run_install_with_urlopen(paths, urlopen)

                if case == "new_install":
                    self.assertIn("Unable to load vo_probe_test", raised.exception.message)
                    self.assertEqual(klipper["restarts"], 0)
                    self.assertFalse(state_path.exists())
                    self.assertFalse(helper.exists())
                    self.assertEqual(list(paths.backup_root.glob("*.zip")) if paths.backup_root.exists() else [], [])
                elif case == "starts":
                    self.assertTrue(helper.is_file())
                    self.assertEqual(klipper["restarts"], 1)
                    self.assertFalse(paths.restart_marker_path.exists())
                    self.assertFalse(saved_variable_verify_marker_path(paths).exists())
                    # With source already current, the next install over a halted Klipper restarts the service itself.
                    klipper["halted"] = True
                    with without_sleeps():
                        self._run_install_with_urlopen(paths, urlopen)
                    self.assertEqual(klipper["restarts"], 2)
                    self.assertFalse(paths.restart_marker_path.exists())
                else:
                    # The files are put back and nothing after them runs; Klipper is started on the files on disk.
                    self.assertIn("put back", raised.exception.message)
                    self.assertEqual(raised.exception.install_outcome, errors.OUTCOME_PUT_BACK)
                    self.assertFalse(helper.exists())
                    self.assertEqual(state_path.read_bytes(), state_before)
                    self.assertFalse(paths.restart_marker_path.exists())
                    self.assertTrue(saved_variable_verify_marker_path(paths).exists())
                    self.assertEqual(klipper["restarts"], 2)

    def _run_install_with_urlopen(self, paths, urlopen):
        return run_install(
            paths,
            self.manifest,
            PlainReporter(io.StringIO()),
            urlopen=urlopen,
        )

    def test_prior_managed_homing_values_migrate(self):
        firmware, source_variant, _ = SOURCE_CASES[0]
        printer_root, paths, stock_source = self._fixture(
            firmware, source_variant=source_variant
        )
        cfg = printer_root / "config/printer.cfg"
        cfg.write_text(
            cfg.read_text(encoding="utf-8")
            .replace("homing_speed: 50", "homing_speed: 100")
            .replace("homing_retract_speed: 200.0", "homing_retract_speed: 1000.0"),
            encoding="utf-8",
        )
        text = cfg.read_text(encoding="utf-8")
        for section in ("z_tilt", "bed_mesh"):
            text = klipper_cfg.set_option_value(text, section, "speed", "600")
        cfg.write_text(text, encoding="utf-8")
        write_installed_state(
            printer_root / "config/vo_state.yaml",
            InstalledState(
                schema_version=1,
                package_id="qidi-max4-optimized",
                package_version=self.manifest.package.version,
                runtime_firmware=firmware,
                backup_label="prior-install",
                installed_at="2026-06-15T00:00:00Z",
                managed_tree=ManagedTreeState(
                    "config/vo-macros", ()
                ),
                patch_ledger=(
                    PatchLedgerEntry(
                        "stepper_x_homing_speed",
                        "config/printer.cfg",
                        "stepper_x",
                        "homing_speed",
                        "50",
                        "100",
                        "applied",
                    ),
                    PatchLedgerEntry(
                        "stepper_y_homing_speed",
                        "config/printer.cfg",
                        "stepper_y",
                        "homing_speed",
                        "50",
                        "100",
                        "applied",
                    ),
                    PatchLedgerEntry(
                        "stepper_x_homing_retract_speed",
                        "config/printer.cfg",
                        "stepper_x",
                        "homing_retract_speed",
                        "200.0",
                        "1000.0",
                        "applied",
                    ),
                    PatchLedgerEntry(
                        "stepper_y_homing_retract_speed",
                        "config/printer.cfg",
                        "stepper_y",
                        "homing_retract_speed",
                        "200.0",
                        "1000.0",
                        "applied",
                    ),
                    *(
                        PatchLedgerEntry(
                            f"{section}_speed",
                            "config/printer.cfg",
                            section,
                            "speed",
                            "150",
                            "600",
                            "applied",
                        )
                        for section in ("z_tilt", "bed_mesh")
                    ),
                ),
            ),
        )

        self._run_install(paths)

        self._assert_homing_speed(printer_root, "65")
        self._assert_homing_retract_speed(printer_root, "500.0")
        text = cfg.read_text(encoding="utf-8")
        for section, option, value in (("z_tilt", "speed", "565"),
                                       ("bed_mesh", "speed", "565"),
                                       ("printer", "max_velocity", "565")):
            self.assertEqual(
                klipper_cfg.resolve_unique_option(text, section, option).value, value)
        state = load_installed_state(
            printer_root / "config/vo_state.yaml"
        )
        speeds = {
            entry.id: entry
            for entry in state.patch_ledger
            if entry.id
            in {"stepper_x_homing_speed", "stepper_y_homing_speed"}
        }
        self.assertEqual({entry.expected for entry in speeds.values()}, {"50"})
        self.assertEqual({entry.desired for entry in speeds.values()}, {"65"})
        self.assertEqual(state.source_patches[0].original_bytes, stock_source)

    def test_auto_update_child_initializes_defaults_and_advances_checksum(self):
        firmware, source_variant, desired_sha256 = SOURCE_CASES[0]
        printer_root, _, _ = self._fixture(
            firmware, source_variant=source_variant
        )
        bundle_root = self._installed_bundle(printer_root, "auto-update-lifecycle-")
        paths = resolve_runtime_paths(
            bundle_root=bundle_root,
            environ=build_env(
                printer_root,
                moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
            ),
        )
        archive = _release_archive()
        checksum = hashlib.sha256(archive).hexdigest()
        auto_update.record_installed_build(paths, "0" * 64, "release")
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        process = {"id": 100}
        child_calls = []
        fallback_urlopen = self._fixture_urlopen(printer_root)

        def urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            if url.endswith(".sha256"):
                return _BytesResponse(f"{checksum} bundle\n".encode())
            if url.endswith(".tar.gz"):
                return _BytesResponse(archive)
            if url.endswith("/printer/info"):
                return _JsonResponse(
                    {"result": {"state": "ready", "process_id": process["id"]}}
                )
            if url.endswith("/machine/services/restart"):
                process["id"] += 1
                return _JsonResponse({"result": "ok"})
            return fallback_urlopen(request, timeout=timeout)

        priorities = []

        def child_run(command, **kwargs):
            child_calls.append((command, kwargs))
            self.assertEqual(kwargs["env"][LOCK_HELD_ENV], "1")
            # The hourly unit ran the check at nice 10 on CPUs 0 and 3; the install it starts runs at nice 0 on every
            # CPU, as before, since board flashes have timing windows.
            self.assertEqual({(priority, cpus) for _, priority, cpus in priorities}, {(0, tuple(range(os.cpu_count())))})
            child_paths = resolve_runtime_paths(
                bundle_root=REPO_ROOT,
                environ=build_env(
                    printer_root,
                    moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
                ),
            )
            run_install(
                child_paths,
                self.manifest,
                PlainReporter(io.StringIO()),
                urlopen=urlopen,
                environ=kwargs["env"],
            )
            return subprocess.CompletedProcess(command, 0)

        def setpriority(which, thread, nice):
            priorities.append((thread, nice, None))

        def sched_setaffinity(thread, cpus):
            priorities[-1] = (thread, priorities[-1][1], tuple(cpus))

        with mock.patch("os.setpriority", side_effect=setpriority), \
                mock.patch("os.sched_setaffinity", side_effect=sched_setaffinity, create=True):
            result = run_auto_update_check(
                paths=paths,
                reporter=PlainReporter(io.StringIO()),
                environ={
                    "VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256",
                    "VO_AUTO_UPDATE_ARCHIVE_URL": "https://example.invalid/latest.tar.gz",
                    INSTALL_NICE_ENV: str(auto_update.INSTALL_NICE),
                },
                urlopen=urlopen,
                run=child_run,
            )

        self.assertEqual(result.action, "updated")
        self.assertEqual(len(child_calls), 1)
        # The release was staged under the installer's cache in the printer user's home, not /tmp, which QIDI's
        # firmware package empties, and nothing of it is left once the bundle is in place.
        self.assertEqual(child_calls[0][0][1], str(bundle_root / "install.sh"))
        self.assertEqual((bundle_root / "install.sh").read_bytes(), b"#!/bin/sh\nexit 0\n")
        self.assertEqual(list(staging_root(paths).iterdir()), [])
        self.assertTrue(staging_root(paths).is_relative_to(printer_root.parent / ".cache"))
        status = valve_oil_status.load_status(paths)
        self.assertEqual((status.run.kind, status.run.state), ("automatic", valve_oil_status.SUCCEEDED))
        saved_variables = (printer_root / "config/saved_variables.cfg").read_text(
            encoding="utf-8"
        )
        self.assertEqual(
            klipper_cfg.resolve_unique_option(
                saved_variables,
                "Variables",
                "vo_keep_loaded_between_prints",
            ).value,
            "1",
        )
        self.assertEqual(
            json.loads(state_path(paths).read_text(encoding="utf-8"))["latest_checksum"],
            checksum,
        )
        self.assertEqual(
            hashlib.sha256(
                (
                    printer_root
                    / "klipper/klippy/extras/homing.py"
                ).read_bytes()
            ).hexdigest(),
            desired_sha256,
        )
        self.assertFalse(paths.restart_marker_path.exists())

    def test_the_installed_bundle_moves_from_the_earlier_folder_and_leaves_a_link(self):
        home = temp_path("bundle-folder-")
        legacy, installed = home / LEGACY_BUNDLE_ROOT_NAME, home / BUNDLE_ROOT_NAME
        legacy.mkdir()
        (legacy / "install.sh").write_text("#!/bin/sh\n", encoding="utf-8")
        # The cache folders under their earlier names go; Valve Oil's own stay.
        for name in (*LEGACY_CACHE_DIRECTORIES, f"{CACHE_DIRECTORY}/addons"):
            (home / name).mkdir(parents=True)
            (home / name / "job.log").write_text("log\n", encoding="utf-8")
        auto_update.retire_legacy_bundle(home)
        self.assertFalse(legacy.is_symlink(), "kept until ~/valve-oil holds the bundle")
        self.assertEqual([str(path.relative_to(home)) for path in sorted((home / ".cache").rglob("*"))],
                         [".cache/valve-oil", ".cache/valve-oil/addons", ".cache/valve-oil/addons/job.log"])
        copy_bundle(legacy, installed, pwd.getpwuid(os.getuid()))
        for _ in range(2):
            auto_update.retire_legacy_bundle(home)
            self.assertEqual(legacy.resolve(), installed.resolve())
            self.assertEqual((legacy / "install.sh").read_text(encoding="utf-8"), "#!/bin/sh\n")
            self.assertEqual(sorted(path.name for path in home.iterdir()), sorted([".cache", legacy.name, installed.name]))

    def test_auto_update_switch_changes_only_enrollment_without_sudo(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        env = build_env(printer_root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats")
        units = printer_root.parent / "system/etc/systemd/system"
        units.mkdir(parents=True)
        env[SYSTEM_ROOT_ENV] = str(printer_root.parent / "system")
        others = sorted(path.name for path in printer_root.iterdir())

        def switch(*flags):
            stream = io.StringIO()
            with mock.patch("subprocess.run", side_effect=AssertionError("the switch ran a command")):
                self.assertEqual(main(["auto-update", *flags, "--plain"], bundle_root=REPO_ROOT, environ=env,
                                      stream=stream), 0)
            return stream.getvalue()

        output = switch("--enable-systemd")
        self.assertIn("Automatic updates are on", output)
        self.assertIn("isn't scheduled", output)
        self.assertEqual(enrollment_path(paths).read_text(encoding="utf-8"), "1\n")
        self.assertEqual(enrollment_path(paths).stat().st_mode & 0o777, 0o600)
        # QIDI's firmware package cleans the config folder; enrollment lives outside it.
        shutil.rmtree(printer_root / "config")
        (printer_root / "config").mkdir()
        self.assertTrue(enrollment_path(paths).exists())
        (units / TIMER_NAME).write_text(TIMER_CONTENT, encoding="utf-8")
        output = switch("--status")
        self.assertIn("Automatic updates are on", output)
        self.assertNotIn("isn't scheduled", output)
        output = switch("--disable")
        self.assertIn("Automatic updates are off", output)
        self.assertEqual(sorted(path.name for path in printer_root.iterdir()), others)
        self.assertTrue((units / TIMER_NAME).exists())
        switch("--enable")
        self.assertTrue(enrollment_path(paths).exists())
        switch("--disable-systemd")
        self.assertFalse(enrollment_path(paths).exists())

    def test_earlier_releases_automatic_update_units_mean_enrolled_and_are_replaced(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        environ = {SYSTEM_ROOT_ENV: str(printer_root.parent / "system")}
        units = printer_root.parent / "system/etc/systemd/system"
        units.mkdir(parents=True)
        legacy_service = ("[Unit]\nDescription=TLTG QIDI Max 4 optimized config auto-update\n"
                          "Wants=network-online.target\nAfter=network-online.target\n\n[Service]\nType=oneshot\n"
                          "User=qidi\nWorkingDirectory=/home/qidi/vo-macros\n"
                          "ExecStart=/home/qidi/vo-macros/auto-update.sh --run\n")
        legacy_timer = ("[Unit]\nDescription=Run TLTG optimized config auto-update hourly\n\n[Timer]\n"
                        "OnBootSec=10min\nOnUnitActiveSec=1h\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n")
        self.assertFalse(auto_update.adopt_legacy_enrollment(paths, environ))
        # Those releases wrote it under the update check's earlier name (issue #445).
        (units / "tltg-optimized-auto-update.timer").write_text(legacy_timer, encoding="utf-8")
        self.assertTrue(auto_update.adopt_legacy_enrollment(paths, environ))
        self.assertTrue(enrollment_path(paths).exists())
        # An uninstall since 26.11.15.1 puts one back as its own unit's preimage, under the current name.
        enrollment_path(paths).unlink()
        (units / "tltg-optimized-auto-update.timer").unlink()
        (units / TIMER_NAME).write_text(legacy_timer, encoding="utf-8")
        self.assertTrue(auto_update.adopt_legacy_enrollment(paths, environ))
        self.assertEqual(auto_update.patch_service(legacy_service), auto_update.SERVICE_CONTENT)
        self.assertEqual(auto_update.patch_timer(legacy_timer), TIMER_CONTENT)
        self.assertEqual(auto_update.patch_timer(""), TIMER_CONTENT)
        with self.assertRaises(InstallerError):
            auto_update.patch_timer(legacy_timer.replace("OnUnitActiveSec=1h", "OnUnitActiveSec=5min"))

    def test_enrolled_current_release_repairs_saved_variables(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        self._run_install(paths)
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_variables_path.write_text(
            saved_variables_path.read_text(encoding="utf-8").replace(
                "vo_keep_loaded_between_prints = 1\n", ""
            ),
            encoding="utf-8",
        )
        checksum = "a" * 64
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        auto_update.record_installed_build(paths, checksum, "release")
        base_urlopen = self._fixture_urlopen(printer_root)

        def urlopen(request, timeout=0):
            if getattr(request, "full_url", str(request)).endswith(".sha256"):
                return _BytesResponse(f"{checksum} bundle\n".encode())
            return base_urlopen(request, timeout=timeout)

        result = run_auto_update_check(
            paths=paths,
            reporter=PlainReporter(io.StringIO()),
            environ={"VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256"},
            urlopen=urlopen,
        )
        self.assertEqual(result.action, "already-current")
        self.assertEqual(
            klipper_cfg.resolve_unique_option(
                saved_variables_path.read_text(encoding="utf-8"),
                "Variables",
                "vo_keep_loaded_between_prints",
            ).value,
            "1",
        )

    def test_unattended_saved_variable_repair_skips_active_and_unavailable_printers(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        self._run_install(paths)
        before = (printer_root / "config/saved_variables.cfg").read_bytes()
        checksum = "a" * 64
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        auto_update.record_installed_build(paths, checksum, "release")

        active_base_urlopen = self._fixture_urlopen(printer_root, state="printing")

        def active_urlopen(request, timeout=0):
            if getattr(request, "full_url", str(request)).endswith(".sha256"):
                return _BytesResponse(f"{checksum} bundle\n".encode())
            return active_base_urlopen(request, timeout=timeout)

        def unavailable_urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            if url.endswith(".sha256"):
                return _BytesResponse(f"{checksum} bundle\n".encode())
            return _JsonResponse({"result": {}})

        def halted_urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            if url.endswith("/printer/info"):
                return _JsonResponse({"result": {"state": "error", "state_message": "Config error", "process_id": 1}})
            return unavailable_urlopen(request, timeout=timeout)

        for urlopen, expected_action in (
            (active_urlopen, "skipped-active-print"),
            (unavailable_urlopen, "skipped-unknown-printer-state"),
            # A Klipper halted on an error isn't idle: nothing is updated onto it.
            (halted_urlopen, "skipped-klipper-not-ready"),
        ):
            result = run_auto_update_check(
                paths=paths,
                reporter=PlainReporter(io.StringIO()),
                environ={
                    "VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256",
                    "VO_AUTO_UPDATE_ARCHIVE_URL": "https://example.invalid/latest.tar.gz",
                },
                urlopen=urlopen,
            )
            self.assertEqual(result.action, expected_action)
        self.assertEqual((printer_root / "config/saved_variables.cfg").read_bytes(), before)

    def test_an_update_that_did_not_finish_is_installed_once_more_over_a_halted_klipper(self):
        # 2026-12-06, Smart 5: an update failed, Klipper was left halted on a config error, and every later check skipped
        # the update because Klipper wasn't ready. Only an update of ours that didn't finish earns one more install.
        printer_root, paths, _ = self._fixture("01.01.06.03")
        self._run_install(paths)
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        environ = {"VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256",
                   "VO_AUTO_UPDATE_ARCHIVE_URL": "https://example.invalid/latest.tar.gz"}

        def printer(klipper_state):
            base = moonraker_urlopen("standby")

            def urlopen(request, timeout=0):
                url = getattr(request, "full_url", str(request))
                if url.endswith(".sha256"):
                    return _BytesResponse(f"{'2' * 64} bundle\n".encode())
                if klipper_state is None and "/printer/" in url:
                    # Klipper keeps failing to start, so Moonraker has no Klipper to ask.
                    raise urllib.error.HTTPError(url, 503, "Klippy Host not connected", None, None)
                if url.endswith("/printer/info"):
                    return _JsonResponse({"result": {"state": klipper_state, "state_message": "Config error",
                                                     "process_id": 1}})
                return base(request, timeout=timeout)
            return urlopen

        def check(klipper_state, *, last_run, installs, fails=False):
            state_path(paths).write_text(json.dumps({"latest_checksum": "1" * 64}), encoding="utf-8")
            if last_run is not None:
                kind, step, state = last_run
                record = valve_oil_status.begin_run(paths, kind=kind, step=step)
                if state != valve_oil_status.RUNNING:
                    valve_oil_status.finish_run(paths, record.id, state=state)
                else:  # a run a power cut stopped: its process is gone
                    valve_oil_status.update_status(paths, lambda status: dataclasses.replace(
                        status, run=dataclasses.replace(status.run, boot_id="an earlier boot")))

            def installer(**_kwargs):
                installs.append(True)
                if fails:
                    raise auto_update.AutoUpdateError("still halted")

            with mock.patch("installer.runtime.auto_update.run_latest_installer", side_effect=installer):
                try:
                    return run_auto_update_check(paths=paths, reporter=PlainReporter(io.StringIO()), environ=environ,
                                                 urlopen=printer(klipper_state)).action
                except auto_update.AutoUpdateError:
                    return "failed"

        failed = ("automatic", "install", valve_oil_status.FAILED)
        stopped = ("update_now", "install", valve_oil_status.RUNNING)
        for label, klipper_state, last_run, expected in (
            ("after a failed automatic update", "error", failed, "updated"),
            ("after an Update now a power cut stopped", "error", stopped, "updated"),
            ("after an update that finished", "error", ("automatic", "install", valve_oil_status.SUCCEEDED),
             "skipped-klipper-not-ready"),
            ("after a board flash failed", "error", ("automatic", "boards", valve_oil_status.FAILED),
             "skipped-klipper-not-ready"),
            ("with Klipper shut down", "shutdown", failed, "skipped-klipper-not-ready"),
            # Valve Oil's launcher started it three times in a row without it becoming ready.
            ("with Valve Oil's Klipper failing to start", None, failed, "updated"),
            ("with Klipper not answering", None, failed, "skipped-unknown-printer-state"),
        ):
            with self.subTest(label):
                installs = []
                status = paths.printer_data_root / klipper_tree.STATUS_FILE
                if label == "with Valve Oil's Klipper failing to start":
                    status.write_text(json.dumps({"running": "valve_oil", "launch_id": "c", "attempts": 3}),
                                      encoding="utf-8")
                self.assertEqual(check(klipper_state, last_run=last_run, installs=installs), expected)
                self.assertEqual(len(installs), expected == "updated")
                status.unlink(missing_ok=True)
        # The install once more fails too: no further tries.
        installs = []
        self.assertEqual(check("error", last_run=failed, installs=installs, fails=True), "failed")
        self.assertEqual(valve_oil_status.load_status(paths).run.step, auto_update.REPAIR_STEP)
        self.assertEqual(check("error", last_run=None, installs=installs), "skipped-klipper-not-ready")
        self.assertEqual(len(installs), 1)

    def test_new_release_waits_while_a_heater_is_on_outside_a_print(self):
        # Restarting Klipper with a heater on shuts its MCU down until a firmware restart.
        printer_root, paths, _ = self._fixture("01.01.06.03")
        old_checksum = "1" * 64
        state_path(paths).write_text(json.dumps({"latest_checksum": old_checksum}), encoding="utf-8")
        enrollment_path(paths).write_text("1\n", encoding="utf-8")

        for heater_targets in (
            {"extruder": 0.0, "heater_bed": 100.0, "heater_generic chamber": 0.0},
            {"extruder": 0.0, "heater_bed": 0.0, "heater_generic chamber": 60.0},
        ):
            with self.subTest(heater_targets=heater_targets):
                printer = moonraker_urlopen("standby", heater_targets=heater_targets)
                opened_urls = []

                def urlopen(request, timeout=0):
                    url = getattr(request, "full_url", str(request))
                    opened_urls.append(url)
                    if url.endswith(".sha256"):
                        return _BytesResponse(f"{'2' * 64} bundle\n".encode())
                    return printer(request, timeout=timeout)

                result = run_auto_update_check(
                    paths=paths,
                    reporter=PlainReporter(io.StringIO()),
                    environ={
                        "VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256",
                        "VO_AUTO_UPDATE_ARCHIVE_URL": "https://example.invalid/latest.tar.gz",
                    },
                    urlopen=urlopen,
                    run=lambda command, **kwargs: self.fail(f"Unexpected command: {command}"),
                )

                self.assertEqual(result.action, "skipped-active-print")
                self.assertFalse(any(url.endswith(".tar.gz") for url in opened_urls))
                self.assertEqual(
                    json.loads(state_path(paths).read_text(encoding="utf-8"))["latest_checksum"], old_checksum
                )

    def test_a_latest_release_older_than_the_installed_one_is_never_installed(self):
        # Found on the Max 4 (2026-11-25): with a build newer than GitHub's latest release installed, the hourly check
        # saw a changed checksum, replaced the bundle folder with the older release and ran its installer, which
        # refused the newer state, leaving a bundle folder whose uninstall can't run. A release withdrawn after
        # printers updated to it would do the same to every enrolled printer, every hour.
        from installer.runtime import update_check

        bundle = self.manifest.package.version
        for latest, waiting in (("26.11.20.1", False), (bundle, True), ("99.1.1.1", True), (None, True)):
            with self.subTest(latest=latest):
                printer_root, paths, urlopen, forbidden, state = self._waiting_printer(latest=latest)
                for reconciliation_required in (False, True):
                    found = update_check.discover(paths, enrolled=True, latest_version=latest,
                                                  reconciliation_required=reconciliation_required,
                                                  release_changed=True, urlopen=urlopen)
                    self.assertEqual(found.release_waiting, waiting)
                    self.assertEqual(found.release_item is not None, waiting)

    def _waiting_printer(self, latest="99.1.1.1"):
        """An installed Max 4 on QIDI firmware this release updates from, with a Box connected since the last install
        on QIDI's Box firmware, a newer release published, and a Klipper restart an earlier install left pending."""
        printer_root, paths, _ = self._fixture("01.01.06.05", source_variant="sync-reset")
        (printer_root / "config/vo_state.yaml").write_text("", encoding="utf-8")
        (printer_root / "config/box.cfg").write_text("[mcu mcu_box1]\nserial: /dev/serial/by-id/usb-box1\n",
                                                     encoding="utf-8")
        paths.restart_marker_path.write_text("{}", encoding="utf-8")
        printer = self.manifest.printer_for_firmware("01.01.06.05")
        box_stock = load_board_manifest(REPO_ROOT, "box", printer)["box"]["stock_version"]
        versions = {"mcu": pinned_board_image(REPO_ROOT, printer, "mcu").version,
                    "mcu THR": pinned_board_image(REPO_ROOT, printer, "thr").version, "mcu mcu_box1": box_stock}
        state = {"print": "standby", "opened": []}

        def urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            state["opened"].append(url)
            if getattr(request, "data", None) is not None:
                self.fail(f"The check changed something: {url}")
            if url.endswith(".sha256"):
                return _BytesResponse(f"{'2' * 64}  valve-oil.tar.gz\n".encode(), url=(
                    f"https://github.com/thelegendtubaguy/valve-oil/releases/download/v{latest}/"
                    "valve-oil.tar.gz.sha256" if latest else url))
            if url.endswith("/printer/info"):
                return _JsonResponse({"result": {"state": "ready", "process_id": 100}})
            if "printer/objects/query" not in url:
                self.fail(f"Unexpected URL: {url}")
            names = [urllib.parse.unquote(part.split("=")[0]) for part in urllib.parse.urlsplit(url).query.split("&")]
            status = {"print_stats": {"state": state["print"]}, "webhooks": {"state": "ready"},
                      "virtual_sdcard": {"is_active": False},
                      "heaters": {"available_heaters": []},
                      **{name: {"mcu_version": version} for name, version in versions.items()}}
            return _JsonResponse({"result": {"status": {name: status[name] for name in names if name in status}}})

        def forbidden(*args, **kwargs):
            raise AssertionError(f"The check changed something: {args} {kwargs}")

        return printer_root, paths, urlopen, forbidden, state

    def test_a_release_fetched_before_the_lock_is_not_fetched_again(self):
        printer_root, paths, urlopen, forbidden, state = self._waiting_printer()
        env = {"VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256"}
        failed = auto_update.prefetch_latest_release(env, urlopen=lambda *args, **kwargs: (_ for _ in ()).throw(OSError()))
        self.assertIsInstance(failed, auto_update.AutoUpdateError)
        result = run_auto_update_check(paths=paths, reporter=PlainReporter(io.StringIO()), environ=env, enrolled=False,
                                       latest=failed, urlopen=urlopen, run=forbidden)
        self.assertEqual(result.action, "skipped-checksum-unavailable")
        self.assertEqual(valve_oil_status.load_status(paths).check.message, messages.AUTO_UPDATE_CHECKSUM_FETCH_FAILED)
        result = run_auto_update_check(paths=paths, reporter=PlainReporter(io.StringIO()), environ=env, enrolled=False,
                                       latest=auto_update.prefetch_latest_release(env, urlopen=urlopen),
                                       urlopen=urlopen, run=forbidden)
        self.assertEqual((result.action, result.checksum), ("checked", "2" * 64))
        self.assertEqual(sum(url.endswith(".sha256") for url in state["opened"]), 1)

    def test_manual_dev_install_records_provenance_and_waits_for_stable_at_least_as_new(self):
        # Turning experimental updates off never installs an older stable release: the dev build stays until a stable
        # release at least as new is out. A manual install leaves no checksum, so the next check mustn't take the same
        # release for a new one either.
        printer_root, paths, _ = self._fixture("01.01.07.01", source_variant="sync-reset")
        bundle = temp_path("manual-dev-bundle-")
        shutil.copytree(REPO_ROOT / "installer", bundle / "installer")
        shutil.copytree(REPO_ROOT / "firmware", bundle / "firmware")
        paths = dataclasses.replace(paths, bundle_root=bundle, installer_root=bundle / "installer")
        version = self.manifest.package.version
        metadata = bundle / "RELEASE_METADATA.yaml"
        metadata.write_text(f'package_version: "{version}"\nchannel: dev\ngit_short_sha: abc1234\nbuild_id: manual-a\n')
        self._run_install(paths)
        recorded = json.loads(state_path(paths).read_text())
        self.assertEqual(recorded["installed_channel"], "dev")
        self.assertEqual(recorded["installed_commit"], "abc1234")
        self.assertEqual(recorded["installed_build_id"], "manual-a")
        self.assertIsNone(recorded["installed_checksum"])
        self.assertFalse(auto_update.experimental_updates(paths))

        def release_waiting(latest):
            result = run_auto_update_check(paths=paths, reporter=PlainReporter(io.StringIO()), enrolled=False,
                                          latest=latest, urlopen=self._fixture_urlopen(printer_root))
            self.assertEqual(result.action, "checked")
            return [item for item in valve_oil_status.load_status(paths).pending if item.kind == valve_oil_status.RELEASE]

        self.assertEqual(release_waiting(("f" * 64, "1.0.0")), [])
        waiting = release_waiting(("e" * 64, version))
        self.assertEqual([(item.version, item.source_change) for item in waiting], [(version, True)])
        # A failed same-version candidate cannot replace the last successful build's provenance.
        metadata.write_text(metadata.read_text().replace("manual-a", "manual-b").replace("abc1234", "def5678"))
        before = state_path(paths).read_bytes()
        with mock.patch("installer.runtime.runner.settle_installed_bundle", side_effect=InstallerError("install failed")):
            with self.assertRaises(InstallerError):
                self._run_install(paths)
        self.assertEqual(state_path(paths).read_bytes(), before)
        # A manual install of the stable release: the same version found again isn't waiting.
        metadata.write_text(f'package_version: "{version}"\nchannel: release\n')
        self._run_install(paths)
        self.assertEqual(release_waiting(("e" * 64, version)), [])
        # Reinstalling from an unpackaged source must not retain the previous archive's identity.
        metadata.unlink()
        self._run_install(paths)
        self.assertIsNone(json.loads(state_path(paths).read_text())["installed_channel"])

    def test_an_older_bundle_is_refused_before_it_replaces_the_installed_one(self):
        # Its installer would refuse the newer installed state after the bundle folder had been replaced, and the check
        # would download and try it again every hour. Refused before the swap, the same archive isn't fetched again.
        printer_root, paths, _ = self._fixture("01.01.07.01", source_variant="sync-reset")
        self._run_install(paths)
        bundle_root = self._installed_bundle(printer_root, "older-bundle-")
        installed_metadata = f'package_version: "{self.manifest.package.version}"\nchannel: release\n'
        (bundle_root / "RELEASE_METADATA.yaml").write_text(installed_metadata, encoding="utf-8")
        paths = dataclasses.replace(paths, bundle_root=bundle_root)
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        auto_update.set_experimental_updates(paths, True)
        archive = _release_archive(metadata=b'package_version: "1.0.0"\nchannel: dev\n')
        checksum = hashlib.sha256(archive).hexdigest()
        fallback_urlopen = self._fixture_urlopen(printer_root)
        opened = []

        def urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            opened.append(url)
            if url.endswith(".sha256"):
                return _BytesResponse(f"{checksum}  valve-oil-dev.tar.gz\n".encode())
            if url.endswith(".tar.gz"):
                return _BytesResponse(archive)
            if url.endswith("/printer/info"):
                return _JsonResponse({"result": {"state": "ready", "process_id": 100}})
            return fallback_urlopen(request, timeout=timeout)

        def check():
            return run_auto_update_check(paths=paths, reporter=PlainReporter(io.StringIO()), environ={}, urlopen=urlopen,
                                         run=mock.Mock(side_effect=AssertionError("the older installer ran")),
                                         start_firmware=mock.Mock(return_value=None), deliver=mock.Mock(),
                                         read_session=mock.Mock(),
                                         disk_usage=lambda path: types.SimpleNamespace(free=2 ** 40))

        with mock.patch("installer.runtime.auto_update._installation_requires_reconciliation", return_value=False), \
                mock.patch("installer.runtime.update_check.apply", return_value=None):
            self.assertEqual(check().action, "skipped-older-release")
            self.assertEqual((bundle_root / "install.sh").read_text(encoding="utf-8"), "#!/bin/sh\n")
            self.assertEqual((bundle_root / "RELEASE_METADATA.yaml").read_text(encoding="utf-8"), installed_metadata)
            self.assertTrue((bundle_root / "installer").is_symlink())
            self.assertEqual(list(staging_root(paths).iterdir()), [])
            status = valve_oil_status.load_status(paths)
            self.assertIn("1.0.0", status.run.message)
            self.assertFalse(any(item.kind == valve_oil_status.RELEASE for item in status.pending))
            opened.clear()
            self.assertEqual(check().action, "already-current")
        self.assertFalse(any(url.endswith(".tar.gz") for url in opened))
        self.assertTrue(any(url == auto_update.DEFAULT_DEV_CHECKSUM_URL for url in opened))

    def test_experimental_feed_uses_checksums_and_leaving_it_waits_for_stable_at_least_as_new(self):
        """The mutable prerelease's checksum, not package.version, drives the dev feed; turning it off installs no
        older stable release."""
        from installer.runtime import update_check

        printer_root, paths, urlopen, forbidden, _ = self._waiting_printer()
        paths.restart_marker_path.unlink()
        state = state_path(paths)
        installed = "99.1.1"
        auto_update.set_experimental_updates(paths, True)
        state.write_text(json.dumps({"latest_checksum": "1" * 64, "installed_version": installed,
                                     "installed_checksum": "1" * 64, "installed_channel": "dev",
                                     "latest_channel": "dev", "keep": "me"}), encoding="utf-8")
        installs = []

        def install(**kwargs):
            installs.append((kwargs["archive_url"], kwargs["expected_checksum"]))

        common = {
            "paths": paths,
            "reporter": PlainReporter(io.StringIO()),
            "environ": {},
            "urlopen": urlopen,
            "run": forbidden,
            "enrolled": True,
            "start_firmware": forbidden,
            "deliver": forbidden,
            "read_session": forbidden,
            "disk_usage": lambda path: types.SimpleNamespace(free=2 ** 40),
        }

        def patched(installer):
            stack = contextlib.ExitStack()
            stack.enter_context(mock.patch("installer.runtime.auto_update._installation_requires_reconciliation",
                                           return_value=False))
            stack.enter_context(mock.patch.object(update_check, "installed_release", return_value=installed))
            stack.enter_context(mock.patch("installer.runtime.auto_update.installed_release", return_value=installed))
            stack.enter_context(mock.patch("installer.runtime.auto_update.run_latest_installer", side_effect=installer))
            return stack

        with patched(install):
            # Same package.version, a new prerelease checksum: it still installs the new dev build.
            result = run_auto_update_check(**common, latest=("2" * 64, self.manifest.package.version))
            self.assertEqual(result.action, "updated")
            self.assertEqual(installs[-1], (auto_update.DEFAULT_DEV_ARCHIVE_URL, "2" * 64))
            self.assertEqual(json.loads(state.read_text())["latest_channel"], "dev")
            # A restart reads the same preference and sees a second dev build with the same package.version.
            self.assertTrue(auto_update.experimental_updates(paths))
            result = run_auto_update_check(**common, latest=("3" * 64, self.manifest.package.version))
            self.assertEqual(result.action, "updated")
            self.assertEqual(installs[-1], (auto_update.DEFAULT_DEV_ARCHIVE_URL, "3" * 64))

        auto_update.set_experimental_updates(paths, False)
        with patched(install):
            # An older stable release isn't waiting and isn't installed.
            run_auto_update_check(**{**common, "enrolled": False}, latest=("4" * 64, "1.0.0"))
        self.assertFalse(any(item.kind == valve_oil_status.RELEASE for item in valve_oil_status.load_status(paths).pending))
        self.assertEqual(len(installs), 2)

        before_failure = state.read_bytes()
        with patched(AutoUpdateError("download failed")):
            with self.assertRaises(AutoUpdateError):
                run_auto_update_check(**common, latest=("5" * 64, installed))
        # A failed stable install never rewrites either the choice or the installed build's state.
        failed = json.loads(state.read_text())
        self.assertEqual(failed["installed_checksum"], json.loads(before_failure)["installed_checksum"])
        self.assertEqual(failed["installed_channel"], "dev")
        self.assertFalse(auto_update.experimental_updates(paths))

        # The stable release of the installed dev build's version is the next one at least as new.
        with patched(install):
            result = run_auto_update_check(**common, latest=("5" * 64, installed))
        self.assertEqual(result.action, "updated")
        self.assertEqual(installs[-1], (auto_update.DEFAULT_ARCHIVE_URL, "5" * 64))
        self.assertEqual(json.loads(state.read_text()), {"keep": "me",
                                                          "installed_channel": "release", "installed_checksum": "5" * 64,
                                                          "installed_version": installed,
                                                          "installed_commit": None, "installed_build_id": None,
                                                          "available_channel": "release", "available_checksum": "5" * 64,
                                                          "latest_channel": "release", "latest_checksum": "5" * 64})

    def test_unenrolled_check_only_publishes_what_is_waiting(self):
        # The safety boundary: without enrollment the check never installs, starts a firmware update, reconciles,
        # reads or flashes a board, stops or restarts a service, or reboots. It records the latest checksum.
        printer_root, paths, urlopen, forbidden, state = self._waiting_printer()
        env = build_env(printer_root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats")
        env["VO_AUTO_UPDATE_CHECKSUM_URL"] = "https://example.invalid/latest.sha256"
        # As the hourly unit runs it: the check stays at the unit's low priority, off Klipper's CPUs.
        env[INSTALL_NICE_ENV] = str(auto_update.INSTALL_NICE)
        before = snapshot_tree(printer_root)
        lock_free_while_fetching = []

        def prefetch(environ, **kwargs):
            # The release is fetched before the check takes the lock, so a slow network never holds up a print start.
            try:
                with acquire(paths.lock_path):
                    lock_free_while_fetching.append(True)
            except errors.LockAcquisitionError:
                lock_free_while_fetching.append(False)
            return auto_update.prefetch_latest_release(environ, urlopen=urlopen)

        def check(**kwargs):
            from installer.runtime.locking import acquire_shared

            with acquire_shared(paths.lock_path):
                # Print admission can proceed throughout an unenrolled check.
                return run_auto_update_check(**kwargs, urlopen=urlopen, run=forbidden, start_firmware=forbidden,
                                             deliver=forbidden, read_session=forbidden)
        with mock.patch("installer.runtime.cli.prefetch_latest_release", side_effect=prefetch), \
                mock.patch("installer.runtime.cli.run_auto_update_check", side_effect=check), \
                mock.patch("installer.runtime.cli.repair_installer_ownership", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.recover_pending_system_optimization", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.maybe_reconcile_system_optimizations", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.maybe_schedule_host_reboot", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.maybe_schedule_recommended_reboot", side_effect=forbidden), \
                mock.patch("os.setpriority", side_effect=forbidden), \
                mock.patch("os.sched_setaffinity", side_effect=forbidden, create=True):
            self.assertEqual(main(["auto-update", "--run", "--plain"], bundle_root=REPO_ROOT, environ=env,
                                  stream=io.StringIO()), 0)
            self.assertEqual(lock_free_while_fetching, [True])
            # A check that finds an install, uninstall, or update running skips without failing its service.
            skipped = io.StringIO()
            with acquire(paths.lock_path), mock.patch("installer.runtime.cli.run_auto_update_check", side_effect=forbidden):
                self.assertEqual(main(["auto-update", "--run", "--plain"], bundle_root=REPO_ROOT, environ=env,
                                      stream=skipped), 0)
            self.assertIn(messages.AUTO_UPDATE_SKIPPED_ANOTHER_RUN, skipped.getvalue())
            self.assertEqual(lock_free_while_fetching, [True, False])  # the second time, this test held it

        self.assertFalse(any(url.endswith(".tar.gz") for url in state["opened"]))
        self.assertEqual(json.loads(state_path(paths).read_text(encoding="utf-8"))["latest_checksum"], "2" * 64)
        written = {"config/vo_auto_update_state.json", valve_oil_status.STATUS_FILE,
                   valve_oil_status.LOCK_FILE, ".vo_installer.lock"}
        after = snapshot_tree(printer_root)
        self.assertEqual({key: value for key, value in after.items() if key not in written},
                         {key: value for key, value in before.items() if key not in written})
        status = valve_oil_status.load_status(paths)
        self.assertEqual((status.check.enrolled, status.check.result), (False, "ok"))
        self.assertEqual([(item.kind, item.version, item.board, item.blocked_by) for item in status.pending], [
            ("release", "99.1.1.1", None, ()),
            ("firmware", self.manifest.printer_for_firmware("01.01.06.05").target_firmware.version, None, ()),
            ("board", pinned_board_image(REPO_ROOT, self.manifest.printer_for_firmware("01.01.06.05"), "box").version,
             "box1", ()),
        ])
        self.assertTrue(paths.restart_marker_path.exists())
        # Enrolled but printing: still nothing changes, and the waiting work says why it hasn't run.
        paths.restart_marker_path.unlink()
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        state["print"] = "printing"
        # It stays at the unit's low priority, off Klipper's CPUs, through the print.
        with mock.patch("os.setpriority", side_effect=forbidden), \
                mock.patch("os.sched_setaffinity", side_effect=forbidden, create=True):
            result = run_auto_update_check(paths=paths, reporter=PlainReporter(io.StringIO()), environ=env,
                                           urlopen=urlopen, run=forbidden, start_firmware=forbidden,
                                           deliver=forbidden, read_session=forbidden)
        self.assertEqual(result.action, "skipped-active-print")
        self.assertTrue(all(item.blocked_by[0].code == "printing" for item in valve_oil_status.load_status(paths).pending))

    def test_a_check_asked_for_on_an_enrolled_printer_only_looks(self):
        # Valve Oil UI's Check now runs `auto-update --run --check-only` whether or not automatic updates are on. On an
        # enrolled printer it publishes what is waiting and why it hasn't run, as the automatic run would, but installs,
        # reconciles, flashes, restarts, and uses sudo for nothing, and leaves the checksum state the next automatic
        # run decides from as it was, so that run still installs what this check found.
        printer_root, paths, urlopen, forbidden, state = self._waiting_printer()
        env = build_env(printer_root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats")
        env["VO_AUTO_UPDATE_CHECKSUM_URL"] = "https://example.invalid/latest.sha256"
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        recorded = {"available_checksum": "1" * 64, "available_channel": "release", "latest_checksum": "1" * 64,
                    "latest_channel": "release"}
        state_path(paths).write_text(json.dumps(recorded), encoding="utf-8")
        before = snapshot_tree(printer_root)
        held_shared = []

        def check(**kwargs):
            from installer.runtime.locking import acquire_shared

            # Print admission can proceed throughout, as for an unenrolled check.
            with acquire_shared(paths.lock_path):
                held_shared.append(True)
            return run_auto_update_check(**kwargs, urlopen=urlopen, run=forbidden, start_firmware=forbidden,
                                         deliver=forbidden, read_session=forbidden)

        with mock.patch("installer.runtime.cli.prefetch_latest_release",
                        side_effect=lambda environ, **kwargs: auto_update.prefetch_latest_release(environ, urlopen=urlopen)), \
                mock.patch("installer.runtime.cli.run_auto_update_check", side_effect=check), \
                mock.patch("installer.runtime.cli.repair_installer_ownership", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.recover_pending_system_optimization", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.maybe_reconcile_system_optimizations", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.maybe_schedule_host_reboot", side_effect=forbidden), \
                mock.patch("installer.runtime.cli.maybe_schedule_recommended_reboot", side_effect=forbidden), \
                mock.patch("installer.runtime.auto_update._complete_pending_activation", side_effect=forbidden):
            output = io.StringIO()
            self.assertEqual(main(["auto-update", "--run", "--check-only", "--plain"], bundle_root=REPO_ROOT,
                                  environ=env, stream=output), 0)
        self.assertEqual(held_shared, [True])
        self.assertIn(messages.AUTO_UPDATE_CHECKED_ONLY, output.getvalue())
        self.assertFalse(any(url.endswith(".tar.gz") for url in state["opened"]))
        self.assertEqual(json.loads(state_path(paths).read_text(encoding="utf-8")), recorded)
        self.assertTrue(paths.restart_marker_path.exists())
        written = {valve_oil_status.STATUS_FILE, valve_oil_status.LOCK_FILE, ".vo_installer.lock"}
        after = snapshot_tree(printer_root)
        self.assertEqual({key: value for key, value in after.items() if key not in written},
                         {key: value for key, value in before.items() if key not in written})
        status = valve_oil_status.load_status(paths)
        self.assertEqual((status.check.enrolled, status.check.result), (True, "ok"))
        self.assertEqual([item.kind for item in status.pending], ["release", "firmware", "board"])
        # --check-only belongs to a run of the check.
        for argv in (["auto-update", "--status", "--check-only"], ["install", "--check-only"]):
            with self.subTest(argv=argv), self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
                parse_args(argv)

    def test_enrolled_check_starts_the_firmware_update_still_waiting_after_the_release(self):
        # The mirror was unreachable when the release was installed; the release is current now.
        printer_root, paths, urlopen, forbidden, _ = self._waiting_printer(latest=None)
        paths.restart_marker_path.unlink()
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        auto_update.record_installed_build(paths, "2" * 64, "release")
        boards = [{"board": board, "state": "current"} for board in ("thr", "mcu")]
        (printer_root / ".vo_board_admission.json").write_text(json.dumps({
            "schema_version": 1, "package_version": self.manifest.package.version, "printer": "max4",
            "firmware": "01.01.06.05", "target_firmware": "01.01.07.01", "new_install": False, "boards": boards}))
        started = []

        def start(**kwargs):
            started.append(kwargs)
            return firmware_update.FirmwareUpdateResult(firmware_update.RUNNING)

        with mock.patch("installer.runtime.auto_update._installation_requires_reconciliation", return_value=False), \
                mock.patch("installer.runtime.auto_update.maybe_repair_saved_variables"):
            result = run_auto_update_check(
                paths=paths, reporter=PlainReporter(io.StringIO()),
                environ={"VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256"},
                urlopen=urlopen, run=forbidden, start_firmware=start, deliver=forbidden, read_session=forbidden,
                disk_usage=lambda path: types.SimpleNamespace(free=2 ** 40))
        self.assertEqual(result.action, "firmware-update-started")
        self.assertEqual([(call["kind"], call["follow"], call["input_stream"]) for call in started],
                         [("automatic", False, None)])

    def test_enrolled_check_waits_for_the_update_window_and_keeps_the_light_off(self):
        # The window is read in the printer's time zone, which the install set from a lookup.
        printer_root, paths, urlopen, forbidden, _ = self._waiting_printer(latest=None)
        paths.restart_marker_path.unlink()
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        auto_update.record_installed_build(paths, "2" * 64, "release")
        (printer_root / ".vo_board_admission.json").write_text(json.dumps({
            "schema_version": 1, "package_version": self.manifest.package.version, "printer": "max4",
            "firmware": "01.01.06.05", "target_firmware": "01.01.07.01", "new_install": False,
            "boards": [{"board": board, "state": "current"} for board in ("thr", "mcu")]}))

        # The printer's own zone, which the install set from a lookup.
        system = printer_root / "system"
        (system / "etc").mkdir(parents=True)
        zone_environ = mock.patch.dict(os.environ, {"VO_SYSTEM_ROOT": str(system)})
        zone_environ.start()
        self.addCleanup(zone_environ.stop)
        printer_time_zone.set_zone(paths, "America/Chicago", source="lookup", run=fake_host_run(system))
        settings = update_window.load_settings(paths)
        self.assertEqual((settings.timezone, settings.timezone_source), ("America/Chicago", "lookup"))

        hour = datetime.now(ZoneInfo("America/Chicago")).hour
        light = {"value": 0.0}

        def printer(request, timeout=0):
            if "output_pin%20caselight" in getattr(request, "full_url", str(request)):
                return _JsonResponse({"result": {"status": {"output_pin caselight": dict(light)}}})
            return urlopen(request, timeout=timeout)

        started = []

        def start(**kwargs):
            started.append(kwargs["kind"])
            return firmware_update.FirmwareUpdateResult(firmware_update.RUNNING)

        def check():
            with mock.patch("installer.runtime.auto_update._installation_requires_reconciliation", return_value=False), \
                    mock.patch("installer.runtime.auto_update.maybe_repair_saved_variables"):
                return run_auto_update_check(
                    paths=paths, reporter=PlainReporter(io.StringIO()),
                    environ={"VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256"},
                    urlopen=printer, run=forbidden, start_firmware=start, deliver=forbidden, read_session=forbidden,
                    disk_usage=lambda path: types.SimpleNamespace(free=2 ** 40))

        # Outside the window (here it wraps past midnight), the check only publishes; the work waits, saying why.
        update_window.set_window(paths, update_window.Window((hour + 1) % 24, hour))
        self.assertEqual(check().action, "skipped-outside-window")
        self.assertEqual(started, [])
        pending = valve_oil_status.load_status(paths).pending
        self.assertTrue(pending)
        self.assertTrue(all("outside_window" in [blocker.code for blocker in item.blocked_by] for item in pending))
        self.assertFalse(update_window.lights_hold_path(paths).exists())

        # Inside it, the firmware update starts, and the light that was off stays off through the Klipper starts.
        update_window.set_window(paths, update_window.Window(hour, (hour + 1) % 24))
        self.assertEqual(check().action, "firmware-update-started")
        self.assertEqual(started, ["automatic"])
        hold = json.loads(update_window.lights_hold_path(paths).read_text(encoding="utf-8"))
        self.assertGreater(hold["until"], time.time())

        # A light that is on is left to Klipper.
        update_window.lights_hold_path(paths).unlink()
        light["value"] = 1.0
        self.assertEqual(check().action, "firmware-update-started")
        self.assertFalse(update_window.lights_hold_path(paths).exists())

    def test_enrolled_auto_update_recovers_after_firmware_config_cleanup(self):
        firmware = "01.01.07.01"
        printer_root, installed_paths, _ = self._fixture(
            firmware, source_variant="sync-reset"
        )
        self._run_install(installed_paths)
        enrollment_path(installed_paths).write_text("1\n", encoding="utf-8")

        saved_variables = (printer_root / "config/saved_variables.cfg").read_bytes()
        box_config = (printer_root / "config/box.cfg").read_bytes()
        shutil.rmtree(printer_root / "config")
        shutil.copytree(
            REPO_ROOT
            / "installer/stock/qidi-max4-defaults/firmwares"
            / firmware
            / "config",
            printer_root / "config",
        )
        (printer_root / "config/saved_variables.cfg").write_bytes(saved_variables)
        (printer_root / "config/box.cfg").write_bytes(box_config)
        (installed_paths.managed_klipper_root / "klippy/extras/homing.py").write_bytes(
            homing_sync_reset_fixture_bytes()
        )

        # The update check of an install that stopped before it moved to ~/valve-oil runs from the earlier folder.
        bundle_root = self._installed_bundle(printer_root, "auto-update-recovery-", LEGACY_BUNDLE_ROOT_NAME)
        paths = resolve_runtime_paths(
            bundle_root=bundle_root,
            environ=build_env(
                printer_root,
                moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
            ),
        )
        self.assertTrue(enrollment_path(paths).exists())
        self.assertFalse(state_path(paths).exists())

        archive = _release_archive()
        checksum = hashlib.sha256(archive).hexdigest()
        process = {"id": 100}
        fallback_urlopen = self._fixture_urlopen(printer_root)

        def urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            if url.endswith(".sha256"):
                return _BytesResponse(f"{checksum} bundle\n".encode())
            if url.endswith(".tar.gz"):
                return _BytesResponse(archive)
            if url.endswith("/printer/info"):
                return _JsonResponse(
                    {"result": {"state": "ready", "process_id": process["id"]}}
                )
            if url.endswith("/machine/services/restart"):
                process["id"] += 1
                return _JsonResponse({"result": "ok"})
            return fallback_urlopen(request, timeout=timeout)

        def child_run(command, **kwargs):
            child_paths = resolve_runtime_paths(
                bundle_root=REPO_ROOT,
                environ=build_env(
                    printer_root,
                    moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
                ),
            )
            run_install(
                child_paths,
                self.manifest,
                PlainReporter(io.StringIO()),
                urlopen=urlopen,
                environ=kwargs["env"],
            )
            return subprocess.CompletedProcess(command, 0)

        result = run_auto_update_check(
            paths=paths,
            reporter=PlainReporter(io.StringIO()),
            environ={
                **build_env(
                    printer_root,
                    moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
                ),
                "VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256",
                "VO_AUTO_UPDATE_ARCHIVE_URL": "https://example.invalid/latest.tar.gz",
            },
            urlopen=urlopen,
            run=child_run,
        )

        self.assertEqual(result.action, "reconciled")
        self.assertEqual(
            json.loads(state_path(paths).read_text(encoding="utf-8"))["latest_checksum"],
            checksum,
        )
        self.assertTrue((printer_root / "config/vo_state.yaml").exists())
        self.assertIn(
            "[include vo-macros/*.cfg]",
            (printer_root / "config/printer.cfg").read_text(encoding="utf-8"),
        )
        self.assertEqual(
            hashlib.sha256(
                (paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes()
            ).hexdigest(),
            SYNC_RESET_DESIRED_HOMING_SHA256,
        )

    def test_uninstall_removes_enrollment_before_the_update_check(self):
        # With nothing else left to uninstall, uninstall still ends automatic updates first, then removes the check's
        # units, its status, and its records.
        printer_root, paths, _ = self._fixture("01.01.06.03")
        environ = {SYSTEM_ROOT_ENV: str(printer_root.parent / "system")}
        units = printer_root.parent / "system/etc/systemd/system"
        units.mkdir(parents=True)
        (units / TIMER_NAME).write_text(TIMER_CONTENT, encoding="utf-8")
        (units / auto_update.SERVICE_NAME).write_text(auto_update.SERVICE_CONTENT, encoding="utf-8")
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        valve_oil_status.record_check(paths, enrolled=True, printer=valve_oil_status.PrinterInfo(),
                                      installed_release=None, pending=())
        enrolled_at_removal = []
        remove = auto_update.remove_auto_update_units
        from installer.runtime import uninstall as uninstall_module
        restore = uninstall_module.restore_system_optimizations

        def removing_units(**kwargs):
            enrolled_at_removal.append(enrollment_path(paths).exists())
            return remove(**kwargs)

        def restoring_host(**kwargs):
            # The units are Valve Oil's host changes, which the host restore removes when it finds them.
            enrolled_at_removal.append(enrollment_path(paths).exists())
            return restore(**kwargs)

        with mock.patch("installer.runtime.uninstall.remove_auto_update_units", side_effect=removing_units), \
                mock.patch("installer.runtime.uninstall.restore_system_optimizations", side_effect=restoring_host):
            result = run_uninstall(paths, self.manifest, self.compatibility, PlainReporter(io.StringIO()),
                                   urlopen=moonraker_urlopen(), environ=environ,
                                   run=fake_host_run(printer_root.parent / "system"))

        self.assertIsNone(result.backup_label)
        self.assertTrue(enrolled_at_removal)
        self.assertNotIn(True, enrolled_at_removal)
        self.assertEqual(list(units.iterdir()), [])
        self.assertFalse(valve_oil_status.status_path(paths).exists())

    def test_auto_update_checksum_mismatch_preserves_bundle_and_release_state(self):
        printer_root, _, _ = self._fixture("01.01.06.03")
        bundle_root = self._installed_bundle(printer_root, "auto-update-mismatch-")
        (bundle_root / "old.txt").write_text("old bundle", encoding="utf-8")
        # An interrupted earlier run's download is cleared too.
        (staging_root(resolve_runtime_paths(bundle_root=bundle_root, environ=build_env(printer_root, moonraker_url="x")))
         / "run-interrupted").mkdir(parents=True)
        paths = resolve_runtime_paths(
            bundle_root=bundle_root,
            environ=build_env(
                printer_root,
                moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
            ),
        )
        old_checksum = "1" * 64
        advertised_checksum = "2" * 64
        state_path(paths).write_text(
            json.dumps({"latest_checksum": old_checksum}), encoding="utf-8"
        )
        enrollment_path(paths).write_text("1\n", encoding="utf-8")
        child_calls = []

        def urlopen(request, timeout=0):
            url = getattr(request, "full_url", str(request))
            if url.endswith(".sha256"):
                return _BytesResponse(f"{advertised_checksum} bundle\n".encode())
            if url.endswith(".tar.gz"):
                return _BytesResponse(b"not the advertised archive")
            if "printer/objects/query" in url or url.endswith("/printer/info"):
                return moonraker_urlopen()(request, timeout=timeout)
            self.fail(f"Unexpected URL: {url}")

        with self.assertRaises(AutoUpdateError):
            run_auto_update_check(
                paths=paths,
                reporter=PlainReporter(io.StringIO()),
                environ={
                    "VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256",
                    "VO_AUTO_UPDATE_ARCHIVE_URL": "https://example.invalid/latest.tar.gz",
                },
                urlopen=urlopen,
                run=lambda command, **kwargs: (
                    child_calls.append(command)
                    or subprocess.CompletedProcess(command, 0)
                ),
            )

        self.assertEqual(child_calls, [])
        self.assertEqual(
            json.loads(state_path(paths).read_text(encoding="utf-8"))[
                "latest_checksum"
            ],
            old_checksum,
        )
        self.assertEqual(
            (bundle_root / "old.txt").read_text(encoding="utf-8"), "old bundle"
        )
        self.assertEqual(list(staging_root(paths).iterdir()), [])

    def test_auto_update_refuses_an_archive_with_an_unsafe_member_and_keeps_nothing_of_it(self):
        """The archive is unpacked in one pass, each member checked before it is written. A member outside the
        bundle's folder, a link, or no install.sh stops the update with the installed bundle as it was, nothing
        written outside the run's folder, and the run's folder removed."""
        printer_root, _, _ = self._fixture("01.01.06.03")
        bundle_root = self._installed_bundle(printer_root, "auto-update-unsafe-")
        (bundle_root / "old.txt").write_text("old bundle", encoding="utf-8")
        paths = resolve_runtime_paths(bundle_root=bundle_root, environ=build_env(
            printer_root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats"))
        enrollment_path(paths).write_text("1\n", encoding="utf-8")

        def archive(*members):
            buffer = io.BytesIO()
            with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
                for name, kind in members:
                    member = tarfile.TarInfo(name)
                    member.type = kind
                    payload = b"#!/bin/sh\nexit 0\n" if kind == tarfile.REGTYPE else b""
                    if kind == tarfile.SYMTYPE:
                        member.linkname = "/home/qidi"
                    member.size = len(payload)
                    tar.addfile(member, io.BytesIO(payload))
            return buffer.getvalue()

        install_sh = (f"{BUNDLE_ROOT_NAME}/install.sh", tarfile.REGTYPE)
        for label, data in (
                ("outside the bundle", archive(install_sh, (f"{BUNDLE_ROOT_NAME}/../escaped.txt", tarfile.REGTYPE))),
                ("another root", archive(install_sh, ("elsewhere/escaped.txt", tarfile.REGTYPE))),
                ("a link", archive((f"{BUNDLE_ROOT_NAME}/escaped", tarfile.SYMTYPE), install_sh)),
                ("no install.sh", archive((f"{BUNDLE_ROOT_NAME}/escaped.txt", tarfile.REGTYPE)))):
            with self.subTest(label):
                checksum = hashlib.sha256(data).hexdigest()
                child_calls = []

                def urlopen(request, timeout=0):
                    url = getattr(request, "full_url", str(request))
                    if url.endswith(".sha256"):
                        return _BytesResponse(f"{checksum} bundle\n".encode())
                    if url.endswith(".tar.gz"):
                        return _BytesResponse(data)
                    if "printer/objects/query" in url or url.endswith("/printer/info"):
                        return moonraker_urlopen()(request, timeout=timeout)
                    self.fail(f"Unexpected URL: {url}")

                with self.assertRaises(AutoUpdateError):
                    run_auto_update_check(
                        paths=paths, reporter=PlainReporter(io.StringIO()),
                        environ={"VO_AUTO_UPDATE_CHECKSUM_URL": "https://example.invalid/latest.sha256",
                                 "VO_AUTO_UPDATE_ARCHIVE_URL": "https://example.invalid/latest.tar.gz"},
                        urlopen=urlopen,
                        run=lambda command, **kwargs: child_calls.append(command) or subprocess.CompletedProcess(command, 0))
                self.assertEqual(child_calls, [])
                self.assertFalse((bundle_root / "escaped.txt").exists() or (bundle_root / "escaped").exists())
                self.assertEqual((bundle_root / "old.txt").read_text(encoding="utf-8"), "old bundle")
                self.assertEqual(list(staging_root(paths).iterdir()), [])
                self.assertFalse(any(staging_root(paths).parent.rglob("escaped*")))

    def test_source_write_failure_rolls_back_source_and_marker(self):
        for firmware, source_variant, _ in RESTORE_CASES:
            with self.subTest(firmware=firmware, source_variant=source_variant):
                printer_root, paths, stock_source = self._fixture(
                    firmware, source_variant=source_variant
                )
                with mock.patch(
                    "installer.runtime.runner.mirror_tree",
                    side_effect=RuntimeError("force failure after source deployment"),
                ):
                    with self.assertRaisesRegex(RuntimeError, "force failure"):
                        self._run_install(paths)

                self.assertEqual(
                    (paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes(),
                    stock_source,
                )
                self.assertFalse(paths.restart_marker_path.exists())
                self.assertFalse(
                    (printer_root / "config/vo_state.yaml").exists()
                )

    def test_restore_rejects_non_idle_printer_after_confirmation_without_replacement(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        install = self._run_install(paths)
        assert install.backup_zip_path is not None
        printer_config = printer_root / "config/printer.cfg"
        printer_config.write_text("[printer]\nmodified: yes\n", encoding="utf-8")
        before = printer_config.read_bytes()

        for state in ("printing", "paused", None):
            with self.subTest(state=state):
                with self.assertRaises((ActivePrintError, PrinterStateError)):
                    run_restore_helper(
                        paths,
                        self.manifest,
                        stream=io.StringIO(),
                        input_stream=io.StringIO("RESTORE\n"),
                        backup_path=str(install.backup_zip_path),
                        urlopen=moonraker_urlopen(state),
                    )
                self.assertEqual(printer_config.read_bytes(), before)

    def test_restore_writes_saved_variables_while_klipper_is_stopped(self):
        # Klipper rewrites the whole saved_variables.cfg from memory on its next save, so a running Klipper would
        # undo the restored file.
        printer_root, paths, _ = self._fixture("01.01.06.03")
        install = self._run_install(paths)
        assert install.backup_zip_path is not None
        saved_variables = printer_root / "config/saved_variables.cfg"
        archived = load_backup_snapshot(
            backup_zip_path=install.backup_zip_path, source_directory="config"
        )["config/saved_variables.cfg"]
        live = saved_variables.read_bytes() + b"z_offset = -1.25\n"

        for state, stop_fails in (("active", False), ("inactive", False), ("active", True)):
            with self.subTest(state=state, stop_fails=stop_fails):
                saved_variables.write_bytes(live)
                calls, run = _klipper_systemctl(saved_variables, state=state, stop_fails=stop_fails)
                restore = functools.partial(
                    run_restore_helper,
                    paths,
                    self.manifest,
                    stream=io.StringIO(),
                    input_stream=io.StringIO("RESTORE\n"),
                    backup_path=str(install.backup_zip_path),
                    urlopen=moonraker_urlopen(),
                    run=run,
                    environ={},
                )
                if stop_fails:
                    with self.assertRaisesRegex(RestoreHelperError, "Could not stop Klipper. Nothing was restored."):
                        restore()
                    self.assertEqual(saved_variables.read_bytes(), live)
                    # It is started again in case the failed stop stopped it anyway.
                    self.assertEqual(calls, [("stop", live), ("start", live)])
                    continue
                self.assertEqual(restore(), 0)
                self.assertEqual(saved_variables.read_bytes(), archived)
                if state == "active":
                    self.assertEqual(calls, [("stop", live), ("start", archived)])
                else:
                    self.assertEqual(calls, [])

    def test_interrupt_after_configuration_write_rolls_back_and_preserves_live_saved_variables(self):
        printer_root, paths, _ = self._fixture("01.01.06.03")
        saved_variables_path = printer_root / "config/saved_variables.cfg"
        saved_before = saved_variables_path.read_bytes()
        printer_before = (printer_root / "config/printer.cfg").read_bytes()

        with mock.patch(
            "installer.runtime.runner.mirror_tree", side_effect=KeyboardInterrupt
        ):
            with self.assertRaises(KeyboardInterrupt):
                self._run_install(paths)

        self.assertEqual((printer_root / "config/printer.cfg").read_bytes(), printer_before)
        self.assertNotEqual(saved_variables_path.read_bytes(), saved_before)
        self.assertIn(
            b"vo_keep_loaded_between_prints = 1", saved_variables_path.read_bytes()
        )
        self.assertFalse(paths.restart_marker_path.exists())
        self.assertFalse((printer_root / "config/vo_state.yaml").exists())

    def test_interrupt_after_configuration_commit_preserves_committed_state(self):
        # The configuration commits with the system changes, which hold Valve Oil's Klipper: stopped before them, the
        # files are put back; stopped after, they stay.
        for step, committed in (("maybe_apply_system_optimizations", False), ("boot_logo.install", True)):
            with self.subTest(step=step):
                printer_root, paths, _ = self._fixture("01.01.06.03")
                printer_before = (printer_root / "config/printer.cfg").read_bytes()
                with mock.patch(f"installer.runtime.runner.{step}", side_effect=KeyboardInterrupt):
                    with self.assertRaises(KeyboardInterrupt):
                        self._run_install(paths)

                self.assertEqual((printer_root / "config/vo_state.yaml").exists(), committed)
                self.assertEqual(paths.restart_marker_path.exists(), committed)
                if committed:
                    self._assert_homing_speed(printer_root, "65")
                else:
                    self.assertEqual((printer_root / "config/printer.cfg").read_bytes(), printer_before)

    def test_source_inclusive_restore_restores_stock_source(self):
        for firmware, source_variant, _ in RESTORE_CASES:
            with self.subTest(firmware=firmware, source_variant=source_variant):
                printer_root, paths, stock_source = self._fixture(
                    firmware, source_variant=source_variant
                )
                install = self._run_install(paths)
                assert install.backup_zip_path is not None
                expected_config = load_backup_snapshot(
                    backup_zip_path=install.backup_zip_path, source_directory="config"
                )
                (printer_root / "config/printer.cfg").write_text(
                    "[printer]\nmodified: yes\n", encoding="utf-8"
                )
                calls, run = _klipper_systemctl(printer_root / "config/saved_variables.cfg")

                result = run_restore_helper(
                    paths,
                    self.manifest,
                    stream=io.StringIO(),
                    input_stream=io.StringIO("RESTORE\nY\n"),
                    backup_path=str(install.backup_zip_path),
                    urlopen=moonraker_urlopen(),
                    run=run,
                    environ={},
                )

                self.assertEqual(result, 0)
                self.assertEqual([verb for verb, _ in calls], ["stop", "start"])
                self.assertEqual(
                    snapshot_runtime_tree(
                        printer_data_root=printer_root, source_directory="config"
                    ),
                    expected_config,
                )
                self.assertEqual(
                    (paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes(),
                    stock_source,
                )
                self.assertFalse(paths.restart_marker_path.exists())

    def test_uninstall_stops_before_any_change_when_a_board_write_is_unverified(self):
        # Uninstall puts QIDI's board firmware back before it changes anything else. A write it couldn't verify leaves
        # the board's record, and the uninstall stops with the printer still installed, so the board's rescue runs
        # with Valve Oil's tools and Klipper as the install left them.
        printer_root, paths, _ = self._fixture("01.01.06.03")
        self._run_install(paths)
        cfg = printer_root / "config/printer.cfg"
        installed = cfg.read_bytes()
        state = paths.printer_data_root / self.manifest.state_file
        record = paths.printer_data_root / THR_RECOVERY_MARKER

        def unverified(**kwargs):
            record.write_text("{}")
            raise InstallerError("THR firmware is unverified.")

        with mock.patch("installer.runtime.uninstall.restore_board_firmware", side_effect=unverified) as restore, \
                self.assertRaises(InstallerError):
            run_uninstall(paths, self.manifest, self.compatibility, PlainReporter(io.StringIO()),
                          input_stream=io.StringIO("Y\nN\n"), urlopen=moonraker_urlopen())
        self.assertTrue(restore.called)
        self.assertEqual((cfg.read_bytes(), state.exists()), (installed, True))
        self.assertFalse(paths.recovery_sentinel_path.exists())

    def test_uninstall_restores_stock_config_and_source(self):
        for firmware, source_variant, _ in RESTORE_CASES:
            with self.subTest(firmware=firmware, source_variant=source_variant):
                printer_root, paths, stock_source = self._fixture(
                    firmware, source_variant=source_variant
                )
                # Operator speeds: two above the 565 mm/s cap, one below it.
                cfg = printer_root / "config/printer.cfg"
                text = klipper_cfg.set_option_value(
                    cfg.read_text(encoding="utf-8"), "bed_mesh", "speed", "700")
                text = klipper_cfg.set_option_value(
                    text, "printer", "max_velocity", "650")
                text = klipper_cfg.set_option_value(text, "z_tilt", "speed", "400")
                # QIDI's 01.01.06.04 config raised query_cycle to 10; X still has the older 5, as after a firmware
                # update, which doesn't rewrite the config.
                stock_cycle = None
                if klipper_cfg.has_section(text, "closed_loop x"):
                    stock_cycle = klipper_cfg.resolve_unique_option(
                        text, "closed_loop x", "query_cycle").value
                    text = klipper_cfg.set_option_value(text, "closed_loop x", "query_cycle", "5")
                # The sections install deletes sit last, in the manifest's order, right above Klipper's SAVE_CONFIG
                # block, where uninstall puts them back.
                deleted = ["filament_switch_sensor filament_switch_sensor"]
                if any(patch.id == "output_pin_beeper" and any(firmware in v.firmwares for v in patch.variants)
                       for patch in self.manifest.patches.delete_sections):
                    deleted.append("output_pin beeper")
                sections = [klipper_cfg.resolve_unique_section(text, name).text.rstrip("\n") for name in deleted]
                for name in deleted:
                    text = klipper_cfg.delete_section(text, name)
                restored = "\n\n".join(sections)
                if klipper_cfg.AUTOSAVE_HEADER not in text:
                    text += (
                        f"\n{klipper_cfg.AUTOSAVE_HEADER}\n"
                        "#*# DO NOT EDIT THIS BLOCK OR BELOW. The contents are auto-generated.\n"
                        "#*#\n#*# [input_shaper]\n#*# shaper_freq_x = 54.2\n"
                    )
                regular, header, saved = text.partition(klipper_cfg.AUTOSAVE_HEADER)
                autosave = header + saved
                text = regular.rstrip("\n") + "\n\n" + restored + "\n\n" + autosave
                cfg.write_text(text, encoding="utf-8")
                self._run_install(paths)
                self._assert_speeds(printer_root, max_velocity="565",
                                    bed_mesh="565", z_tilt="400")
                installed = cfg.read_text(encoding="utf-8")
                self.assertTrue(installed.endswith("\n" + autosave))
                self.assertFalse(klipper_cfg.has_section(
                    installed, "filament_switch_sensor filament_switch_sensor"))

                # Valve Oil's copy of QIDI's update folder (update_folder.py) is Valve Oil's state and goes too.
                copy = printer_root / ".vo_qidi_update_folder"
                copy.mkdir()
                (copy / "set").write_text(firmware + "\n", encoding="utf-8")

                responses = io.StringIO("Y\nunused\n")
                base_urlopen = moonraker_urlopen()
                idle_checks = 0

                def uninstall_urlopen(request, timeout=0):
                    nonlocal idle_checks
                    url = getattr(request, "full_url", str(request))
                    if "/printer/objects/query?print_stats" in url:
                        idle_checks += 1
                    return base_urlopen(request, timeout=timeout)

                run_uninstall(
                    paths,
                    self.manifest,
                    self.compatibility,
                    PlainReporter(io.StringIO()),
                    input_stream=responses,
                    urlopen=uninstall_urlopen,
                )
                self.assertFalse(copy.exists())

                self.assertEqual(idle_checks, 2)
                self.assertEqual(responses.readline(), "unused\n")
                self._assert_homing_speed(printer_root, "50")
                self._assert_speeds(printer_root, max_velocity="650",
                                    bed_mesh="700", z_tilt="400")
                uninstalled = cfg.read_text(encoding="utf-8")
                if stock_cycle is not None:
                    for axis in ("x", "y"):
                        self.assertEqual(klipper_cfg.resolve_unique_option(
                            uninstalled, f"closed_loop {axis}", "query_cycle").value, stock_cycle)
                self.assertTrue(uninstalled.endswith(
                    "\n" + restored + "\n\n" + autosave))
                self.assertEqual(
                    (paths.managed_klipper_root / "klippy/extras/homing.py").read_bytes(),
                    stock_source,
                )
                self.assertFalse(
                    (printer_root / "config/vo_state.yaml").exists()
                )
                saved_variables = (
                    printer_root / "config/saved_variables.cfg"
                ).read_text(encoding="utf-8")
                self.assertEqual(
                    klipper_cfg.resolve_unique_option(
                        saved_variables,
                        "Variables",
                        "vo_keep_loaded_between_prints",
                    ).value,
                    "1",
                )


class _BytesResponse:
    def __init__(self, body: bytes, url: str = ""):
        self.body = io.BytesIO(body)
        self.url = url

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc, traceback):
        return False

    def read(self, size=-1):
        return self.body.read(size)

    def geturl(self):
        return self.url


def _release_archive(*, metadata: bytes | None = None) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        files = [("install.sh", b"#!/bin/sh\nexit 0\n")]
        if metadata is not None:
            files.append(("RELEASE_METADATA.yaml", metadata))
        for name, payload in files:
            member = tarfile.TarInfo(f"{BUNDLE_ROOT_NAME}/{name}")
            member.mode = 0o755
            member.size = len(payload)
            archive.addfile(member, io.BytesIO(payload))
    return buffer.getvalue()
