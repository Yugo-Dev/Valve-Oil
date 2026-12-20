from __future__ import annotations

import copy
import hashlib
import io
import json
import random
import shutil
import subprocess
import sys
import tempfile
import types
import unittest
from unittest import mock
from dataclasses import replace
from pathlib import Path

from installer.runtime import klipper_cfg, yaml_twin
from installer.runtime.backup import requires_external_backup_manifest
from installer.runtime.board_images import (
    BOARD_MANIFESTS,
    board_manifest_path,
    managed_boards,
    pinned_board_image,
    validate_board_targets,
)
from installer.runtime.cli import resolve_runtime_paths
from installer.runtime.compatibility import (
    CompatibilityValidationError,
    load_supported_upgrade_sources,
    parse_supported_upgrade_sources,
    validate_installed_state_identity,
    validate_manifest_compatibility,
    validate_patch_ledger,
)
import yaml

from installer.runtime.manifest import ManifestValidationError, load_manifest, parse_manifest
from installer.runtime.models import (
    InstalledState,
    ManagedTreeState,
    PatchLedgerEntry,
    SourcePatchState,
)
from installer.runtime.reporter import PlainReporter
from installer.runtime.runner import run_install
from installer.runtime.source_patches import SourcePatchError, validate_source_state
from installer.runtime import auto_update, board_firmware, state_file
from installer.runtime.fs_atomic import atomic_write_text
from installer.runtime.state_file import (
    StateValidationError,
    copy_path,
    load_installed_state,
    render_state,
    state_present,
    write_installed_state,
)
from installer.runtime.uninstall import run_uninstall
from installer.tests.helpers import (
    REPO_ROOT,
    as_earlier_releases_wrote_state,
    build_env,
    copy_base_runtime,
    load_source,
    moonraker_urlopen,
    temp_path,
)


class InstallerCompatibilityTests(unittest.TestCase):
    def setUp(self) -> None:
        self.manifest = load_manifest(REPO_ROOT / "installer/package.yaml")
        self.envelope = load_supported_upgrade_sources(
            REPO_ROOT / "installer/supported_upgrade_sources.yaml"
        )

    def test_cumulative_envelope_matches_captured_old_profile_union(self) -> None:
        canonical = {
            "allowed_patch_targets": [item.__dict__ for item in self.envelope.allowed_patch_targets],
            "source_patches": [item.__dict__ for item in self.envelope.source_patches],
        }
        digest = hashlib.sha256(
            json.dumps(canonical, sort_keys=True, separators=(",", ":")).encode()
        ).hexdigest()
        self.assertEqual(self.envelope.schema_version, 2)
        self.assertEqual(len(self.envelope.allowed_patch_targets), 60)
        self.assertEqual(len(self.envelope.source_patches), 41)
        self.assertEqual(
            digest,
            "c0feb1112506615874e72f2e7c082a1cf6e573de4a48f787e45ce00bbdf06e5f",
        )

    def test_json_twins_are_read_only_for_the_yaml_they_were_made_from(self) -> None:
        """A bundle reads package.yaml and the upgrade envelope from their JSON twins. A YAML edited after the bundle
        was built, as a sideload or an operator might, is read from the YAML; a twin never stands in for other text."""
        folder = Path(tempfile.mkdtemp(prefix="vo-yaml-twin-"))
        self.addCleanup(shutil.rmtree, folder, ignore_errors=True)
        for name, load in (("package.yaml", load_manifest), ("supported_upgrade_sources.yaml", load_supported_upgrade_sources)):
            with self.subTest(name):
                path = folder / name
                # Text no earlier load parsed, so the parse below can't come from memory.
                path.write_text((REPO_ROOT / "installer" / name).read_text(encoding="utf-8") + "# a bundle's copy\n",
                                encoding="utf-8")
                yaml_twin.write(path)
                expected = load(REPO_ROOT / "installer" / name)
                with mock.patch.object(yaml, "safe_load", side_effect=AssertionError("parsed the YAML")):
                    self.assertEqual(load(path), expected)
                # The twin of the earlier text no longer counts once the YAML changes.
                edited = path.read_text(encoding="utf-8").replace("schema_version:", "schema_version: 99 #", 1)
                path.write_text(edited, encoding="utf-8")
                with self.assertRaises((ManifestValidationError, CompatibilityValidationError)):
                    load(path)
        with self.assertRaises(ValueError):
            yaml_twin.render("built: 2026-12-08\n", yaml.safe_load("built: 2026-12-08\n"))
        with self.assertRaises(ValueError):
            yaml_twin.render("1: one\n", yaml.safe_load("1: one\n"))

    def test_manifest_rejects_printers_that_share_an_identity(self) -> None:
        # Patch variants are keyed by firmware version, so a version or SOC file prefix
        # claimed by two printers would let one printer's patches apply to the other.
        raw = yaml.safe_load((REPO_ROOT / "installer/package.yaml").read_text(encoding="utf-8"))
        max4 = raw["printers"][0]
        shared_firmware = {**max4, "id": "other", "soc_file_prefix": "QD_OTHER_SOC_", "firmware": [max4["firmware"][-1]]}
        shared_prefix = {**max4, "id": "other", "soc_file_prefix": "QD_MAX4_", "firmware": ["09.09.09.09"]}
        # A printer whose versions repeat another's must key every firmware with its prefix.
        unkeyed = {**max4, "id": "other", "soc_file_prefix": "QD_OTHER_SOC_", "firmware_key_prefix": "other-",
                   "firmware": ["other-09.09.09.09", "09.09.09.08"]}
        for other in (shared_firmware, shared_prefix, unkeyed):
            with self.subTest(other=other["soc_file_prefix"]):
                with self.assertRaises(ManifestValidationError):
                    parse_manifest({**raw, "printers": [max4, other]})

    def test_zerotier_loads_tun_on_the_q2_kernel_but_zram_stays_off_there(self) -> None:
        manifest = load_manifest(REPO_ROOT / "installer/package.yaml")
        q2_kernel = "#1 SMP PREEMPT Thu Feb 27 14:22:34 CST 2025"
        zram = manifest.system_optimizations.zram_swap
        (zerotier,) = (addon for addon in manifest.addons.catalog if addon.id == "zerotier")
        self.assertNotIn(q2_kernel, zram.kernel_versions)
        self.assertEqual(zerotier.kernel_versions, zram.kernel_versions + (q2_kernel,))

    def test_extra_kernel_builds_are_checked_like_zrams(self) -> None:
        raw = yaml.safe_load((REPO_ROOT / "installer/package.yaml").read_text(encoding="utf-8"))
        catalog = raw["addons"]["catalog"]
        zerotier = next(addon for addon in catalog if addon["id"] == "zerotier")
        zram_build = raw["system_optimizations"]["zram_swap"]["kernel_versions"][0]
        without_modules = {key: value for key, value in zerotier.items() if key != "kernel_modules"}
        for name, addon in (
            ("quote", {**zerotier, "extra_kernel_versions": ["#1 SMP PREEMPT 'x"]}),
            ("repeat", {**zerotier, "extra_kernel_versions": [zram_build]}),
            ("no modules", without_modules),
        ):
            with self.subTest(name):
                broken = copy.deepcopy(raw)
                broken["addons"]["catalog"] = [addon if item["id"] == "zerotier" else item for item in catalog]
                with self.assertRaises(ManifestValidationError):
                    parse_manifest(broken)

    def test_preflight_checks_only_what_every_printer_has(self) -> None:
        # Each firmware splits its stock macros into different files; its guarded patches check those.
        preflight = load_manifest(REPO_ROOT / "installer/package.yaml").preflight
        self.assertEqual(
            (preflight.required_files, [(spec.file, spec.section) for spec in preflight.required_sections],
             [(spec.file, spec.line) for spec in preflight.required_lines]),
            (("config/printer.cfg",), [("config/printer.cfg", "save_variables")],
             [("config/printer.cfg", "[include klipper-macros-qd/*.cfg]")]),
        )

    def test_absent_option_reads_alike_as_null_or_placeholder_and_is_never_a_desired_value(self) -> None:
        # package.yaml writes an absent option as a string because releases up to 26.12.03.2 load the new
        # package.yaml after an update and reject null; this release reads both as the same absent option.
        raw = yaml.safe_load((REPO_ROOT / "installer/package.yaml").read_text(encoding="utf-8"))
        index = next(i for i, patch in enumerate(raw["patches"]["set_options"]) if patch["id"] == "crowsnest_slowdown")

        def parsed(**change):
            document = copy.deepcopy(raw)
            document["patches"]["set_options"][index]["variants"][0].update(change)
            return parse_manifest(document)

        placeholder = parsed().patches.set_options[index].variants[0]
        self.assertEqual(raw["patches"]["set_options"][index]["variants"][0]["expected"], klipper_cfg.OPTION_ABSENT)
        self.assertEqual(parsed(expected=None).patches.set_options[index].variants[0], placeholder)
        for case, change in {
            "placeholder as the desired value": {"desired": klipper_cfg.OPTION_ABSENT},
            "maximum for an added option": {"maximum": 10},
        }.items():
            with self.subTest(case=case), self.assertRaises(ManifestValidationError):
                parsed(**change)

    def test_target_firmware_comes_only_from_the_mirror_and_updates_every_older_firmware(self) -> None:
        raw = yaml.safe_load((REPO_ROOT / "installer/package.yaml").read_text(encoding="utf-8"))
        target = raw["printers"][0]["target_firmware"]
        older = next(iter(target["update_from"]))
        invalid = {
            "other mirror": {"mirror": "someone/Qidi-Max4-Defaults"},
            "other repository": {"repository": "someone/Qidi-Q2-Defaults"},
            # Earlier releases' parsers would refuse the whole file.
            "repository beside a mirror earlier releases refuse": {"mirror": "thelegendtubaguy/Qidi-Q2-Defaults",
                                                                    "repository": "thelegendtubaguy/Qidi-Q2-Defaults"},
            "tag of another archive": {"sha256": "0" * 64},
            "another printer's archive": {"archive": target["archive"].replace("QD_MAX4_", "QD_PLUS5_")},
            "empty archive": {"size": 0},
            "not the newest firmware": {"version": older},
            "older firmware left out": {"update_from": {k: v for k, v in target["update_from"].items() if k != older}},
            "older firmware without a board": {"update_from": {**target["update_from"], older: {"mcu": "02.01.01.11", "thr": "02.02.01.08", "box": "02.03.01.21"}}},
            "two target board versions": {"boards": {**target["boards"], "mcu": ["02.01.01.11", "02.01.01.12"]}},
        }
        for case, change in invalid.items():
            with self.subTest(case=case):
                printers = copy.deepcopy(raw["printers"])
                printers[0]["target_firmware"].update(change)
                with self.assertRaises(ManifestValidationError):
                    parse_manifest({**raw, "printers": printers})

        # A printer whose mirror earlier releases' parsers don't know downloads from its repository, target and
        # restore sets alike.
        q2 = next(printer for printer in self.manifest.printers if printer.id == "q2")
        self.assertEqual({q2.target_firmware.mirror, *(item.mirror for item in q2.restore_sets)},
                         {"thelegendtubaguy/Qidi-Q2-Defaults"})
        self.assertTrue(q2.target_firmware.url.startswith("https://github.com/thelegendtubaguy/Qidi-Q2-Defaults/"))

        # A firmware QIDI published twice with different board images may change that board.
        printers = copy.deepcopy(raw["printers"])
        printers[0]["target_firmware"]["update_from"][older] = {
            **target["boards"], "mcu": ["02.01.01.11", target["boards"]["mcu"]]}
        spec = parse_manifest({**raw, "printers": printers}).printers[0].target_firmware
        self.assertEqual([spec.changes_board(board, older) for board in ("mcu", "thr")], [True, False])
        self.assertFalse(any(spec.changes_board(board, spec.version) for board in spec.boards.boards))
        with self.assertRaises(ValueError):
            spec.changes_board("mcu", "09.09.09.09")

    def test_restore_sets_pin_qidi_update_folder_for_every_firmware(self) -> None:
        # The USB hand-off restores QIDI's update folder from these, so every listed firmware needs pinned files from
        # its own mirror package, without the system package.
        raw = yaml.safe_load((REPO_ROOT / "installer/package.yaml").read_text(encoding="utf-8"))
        sets = raw["printers"][0]["restore_sets"]
        pin = {"size": 1, "sha256": "0" * 64}
        twice = {name: entry for name, entry in sets.items() if name.startswith("01.01.06.04_")}
        invalid = {
            "firmware left out": {k: v for k, v in sets.items() if k != "01.01.06.05"},
            "unlisted firmware": {**sets, "09.09.09.09": sets["01.01.06.05"]},
            "file without a size": {**sets, "01.01.06.05": {**sets["01.01.06.05"], "files": {
                **sets["01.01.06.05"]["files"], "QD_MAX4_MCU.bin": {"sha256": "0" * 64}}}},
            "system package": {**sets, "01.01.06.05": {**sets["01.01.06.05"], "files": {
                **sets["01.01.06.05"]["files"], "QD_MAX4_SOC_01.01.06.05_20260804_Release_NA": pin}}},
            "path in a file name": {**sets, "01.01.06.05": {**sets["01.01.06.05"], "files": {
                **sets["01.01.06.05"]["files"], "../MCU.bin": pin}}},
            "another firmware's archive": {**sets, "01.01.06.05": {**sets["01.01.06.05"],
                                                                   "archive": "QD_MAX4_01.01.06.03_20260507_Release.zip"}},
            "another printer's release": {**sets, "01.01.06.05": {**sets["01.01.06.05"],
                                                                  "release": "qidi-plus5-firmware-01.01.06.05"}},
            "a twice-published firmware without its date": {
                **{k: v for k, v in sets.items() if k not in twice}, "01.01.06.04": next(iter(twice.values())),
                **dict(list(twice.items())[1:])},
            "target set from another archive": {**sets, "01.01.07.02": {
                **sets["01.01.07.02"], "archive": "QD_MAX4_01.01.07.02_20261124_Release.zip"}},
        }
        for case, change in invalid.items():
            with self.subTest(case=case):
                printers = copy.deepcopy(raw["printers"])
                printers[0]["restore_sets"] = change
                with self.assertRaises(ManifestValidationError):
                    parse_manifest({**raw, "printers": printers})
        max4 = self.manifest.printers[0]
        self.assertEqual([item.name for item in max4.restore_sets if item.firmware == "01.01.06.04"],
                         ["01.01.06.04_20260609", "01.01.06.04_20260612"])

    def test_board_images_are_pinned_for_each_target_firmware(self) -> None:
        validate_board_targets(self.manifest, REPO_ROOT)
        # The THR gets this project's build everywhere, the Box wherever its manifest pins it; the mainboard build only
        # with closed-loop drivers, and the Smart 5's i.MX RT mainboard is not managed. The Q2 and Q2C share the Max 4's
        # THR image, and their Boxes get the same Box build, from QIDI's 02.03.01.21 in place of the 02.03.01.13 their
        # packages carry; no Valve Oil image is built from their mainboard.
        expected = {"max4": {"thr": True, "box": True, "mcu": True}, "plus5": {"thr": True, "box": True, "mcu": False},
                    "smart5": {"thr": True, "box": True}, "q2": {"thr": True, "box": True},
                    "q2c": {"thr": True, "box": True}}
        self.assertEqual({printer.id: {board: pinned_board_image(REPO_ROOT, printer, board).is_project_build
                                       for board in managed_boards(REPO_ROOT, printer)}
                          for printer in self.manifest.printers}, expected)
        smart5 = next(printer for printer in self.manifest.printers if printer.id == "smart5")
        with self.assertRaises(ValueError):
            pinned_board_image(REPO_ROOT, smart5, "mcu")
        # Only the Q2's and Q2C's packages carry Box firmware no Box manifest is built from; the Box manifest lists it as
        # carried.
        built_from = {json.loads((REPO_ROOT / path).read_text())["box"]["stock_version"] for path in BOARD_MANIFESTS["box"]}
        self.assertEqual({printer.id for printer in self.manifest.printers
                          if printer.target_firmware.board_version("box") not in built_from}, {"q2", "q2c"})
        q2 = next(printer for printer in self.manifest.printers if printer.id == "q2")
        self.assertEqual([board_manifest_path(REPO_ROOT, q2, board) for board in ("thr", "mcu", "box")],
                         ["firmware/max4-thr-valve-oil-v2.json", None, "firmware/max4-box-valve-oil-v5.json"])
        q2_firmware = q2.target_firmware.version
        plus5 = next(printer for printer in self.manifest.printers if printer.target_firmware.board_version("closed_loop") is None)
        changes = {
            "mainboard build without closed-loop drivers": ("mcu", lambda m: m["targets"].update({plus5.target_firmware.version: "patched"})),
            "no image for a target": ("thr", lambda m: m["targets"].pop(plus5.target_firmware.version)),
            "two images for a target": ("thr", lambda m: m["targets"].update({smart5.target_firmware.version: "patched"})),
            "image for firmware no printer targets": ("box", lambda m: m["targets"].update({"09.09.09.09": "patched"})),
            "unknown build": ("box", lambda m: m["targets"].update({plus5.target_firmware.version: "latest"})),
            "built from another board image": ("box", lambda m: m["box"].update(stock_version="02.03.01.22")),
            "predecessor no older package carries": ("mcu", lambda m: m["mcu"]["predecessors"][0].update(version="02.01.01.10")),
            "no Box image for a target that carries the Box image": (
                "box", lambda m: m["targets"].pop(plus5.target_firmware.version)),
            "a package carrying another Box image with no carried entry": ("box", lambda m: m["box"].pop("carried")),
            "no Box image for a target with a carried entry": ("box", lambda m: m["targets"].pop(q2_firmware)),
            "carried entry for a firmware the manifest doesn't pin": (
                "box", lambda m: m["box"]["carried"][0]["firmware"].append("09.09.09.09")),
            "carried entry for a firmware carrying the stock image": (
                "box", lambda m: m["box"]["carried"][0]["firmware"].append(plus5.target_firmware.version)),
            "carried entry of another version than the package carries": (
                "box", lambda m: m["box"]["carried"][0].update(version="02.03.01.12")),
        }
        for case, (board, change) in changes.items():
            with self.subTest(case=case):
                bundle = Path(tempfile.mkdtemp(prefix="board-targets-"))
                self.addCleanup(shutil.rmtree, bundle)
                shutil.copytree(REPO_ROOT / "firmware", bundle / "firmware")
                path = bundle / BOARD_MANIFESTS[board][0]
                data = json.loads(path.read_text())
                change(data)
                path.write_text(json.dumps(data))
                with self.assertRaises(ManifestValidationError):
                    validate_board_targets(self.manifest, bundle)

    def test_parser_rejects_malformed_duplicate_and_unsafe_envelope_entries(self) -> None:
        raw = {
            "schema_version": 2,
            "allowed_patch_targets": [
                {"file": "config/printer.cfg", "section": "stepper_x", "option": "homing_speed"}
            ],
            "source_patches": [
                {
                    "id": "homing",
                    "destination": "klippy/extras/homing.py",
                    "firmware": "01.01.06.03",
                    "original_sha256": "a" * 64,
                    "desired_sha256": "b" * 64,
                }
            ],
        }
        invalid_documents = []
        duplicate_target = copy.deepcopy(raw)
        duplicate_target["allowed_patch_targets"].append(
            duplicate_target["allowed_patch_targets"][0]
        )
        invalid_documents.append(duplicate_target)
        duplicate_source = copy.deepcopy(raw)
        duplicate_source["source_patches"].append(duplicate_source["source_patches"][0])
        invalid_documents.append(duplicate_source)
        bad_hash = copy.deepcopy(raw)
        bad_hash["source_patches"][0]["desired_sha256"] = "not-a-hash"
        invalid_documents.append(bad_hash)
        escaped_path = copy.deepcopy(raw)
        escaped_path["source_patches"][0]["destination"] = "klippy/../secrets.py"
        invalid_documents.append(escaped_path)
        unsupported_root = copy.deepcopy(raw)
        unsupported_root["allowed_patch_targets"][0]["file"] = "outside/printer.cfg"
        invalid_documents.append(unsupported_root)

        for document in invalid_documents:
            with self.subTest(document=document):
                with self.assertRaises(CompatibilityValidationError):
                    parse_supported_upgrade_sources(document)

    def test_current_manifest_requires_envelope_coverage(self) -> None:
        missing_target = replace(
            self.envelope,
            allowed_patch_targets=self.envelope.allowed_patch_targets[1:],
        )
        with self.assertRaises(CompatibilityValidationError):
            validate_manifest_compatibility(self.manifest, missing_target)

        needed = self.manifest.install.source_patches[0].variants[0].desired_sha256
        missing_source = replace(
            self.envelope,
            source_patches=tuple(
                item for item in self.envelope.source_patches
                if item.desired_sha256 != needed
            ),
        )
        with self.assertRaises(CompatibilityValidationError):
            validate_manifest_compatibility(self.manifest, missing_source)

    def test_installed_identity_and_patch_ledger_are_admitted_independently(self) -> None:
        allowed = self.envelope.allowed_patch_targets[0]
        state = _state(
            package_id=self.manifest.package.id,
            package_version="26.04.21.1",
            patch_ledger=(
                PatchLedgerEntry(
                    "historical",
                    allowed.file,
                    allowed.section,
                    allowed.option,
                    "old",
                    "new",
                    "applied",
                ),
            ),
        )
        for package_version in ("26.04.21.1", "26.10.28.4", "99.01.01.1"):
            validate_installed_state_identity(
                replace(state, package_version=package_version), self.manifest
            )
        validate_patch_ledger(state, self.envelope)

        with self.assertRaises(CompatibilityValidationError):
            validate_installed_state_identity(
                replace(state, package_id="unrelated-package"), self.manifest
            )
        with self.assertRaises(CompatibilityValidationError):
            validate_patch_ledger(
                replace(
                    state,
                    patch_ledger=(
                        replace(state.patch_ledger[0], file="config/unknown.cfg"),
                    ),
                ),
                self.envelope,
            )

    def test_external_backup_manifest_boundary_requires_numeric_versions(self) -> None:
        cases = (
            ("26.07.13.2", False, False),
            ("26.07.26.1", False, True),
            ("26.99.99.1", False, True),
            ("not-a-version", False, True),
            (None, False, True),
            ("26.04.21.1", True, True),
        )
        for package_version, declares_source, expected in cases:
            with self.subTest(package_version=package_version, declares_source=declares_source):
                self.assertEqual(
                    requires_external_backup_manifest(
                        package_version=package_version,
                        state_declares_source_patches=declares_source,
                    ),
                    expected,
                )

    def test_prior_state_identity_rejection_precedes_backup(self) -> None:
        printer_root, paths = _runtime_paths()
        write_installed_state(
            printer_root / self.manifest.state_file,
            _state(
                package_id="unrelated-package",
                package_version="26.04.21.1",
                patch_ledger=(),
            ),
        )
        with mock.patch("installer.runtime.runner.create_config_backup") as backup:
            with self.assertRaises(Exception) as raised:
                run_install(
                    paths,
                    self.manifest,
                    PlainReporter(io.StringIO()),
                    urlopen=moonraker_urlopen(),
                )
        self.assertEqual(type(raised.exception).__name__, "PreviousPackageValidationError")
        backup.assert_not_called()

    def test_direct_historical_update_and_uninstall_need_no_migration_chain(self) -> None:
        # Identity admission of every version is covered above; one end-to-end pass from the oldest is enough.
        version = "26.04.21.1"
        printer_root, paths = _runtime_paths()
        run_install(
            paths,
            self.manifest,
            PlainReporter(io.StringIO()),
            urlopen=moonraker_urlopen(
                saved_variables_path=printer_root / "config/saved_variables.cfg"
            ),
        )
        state_path = printer_root / self.manifest.state_file
        prior = load_installed_state(state_path)
        write_installed_state(state_path, replace(prior, package_version=version))

        run_install(
            paths,
            self.manifest,
            PlainReporter(io.StringIO()),
            urlopen=moonraker_urlopen(
                saved_variables_path=printer_root / "config/saved_variables.cfg"
            ),
        )
        self.assertEqual(
            load_installed_state(state_path).package_version,
            self.manifest.package.version,
        )

        write_installed_state(
            state_path,
            replace(load_installed_state(state_path), package_version=version),
        )
        run_uninstall(
            paths,
            self.manifest,
            self.envelope,
            PlainReporter(io.StringIO()),
            input_stream=io.StringIO("Y\nN\n"),
            urlopen=moonraker_urlopen(),
        )
        self.assertFalse(state_path.exists())

    def test_source_ledger_requires_cumulative_provenance(self) -> None:
        patch = self.manifest.install.source_patches[0]
        variant = patch.variants[0]
        entry = SourcePatchState(
            patch.id,
            patch.destination,
            variant.firmware,
            variant.expected_sha256,
            variant.desired_sha256,
            0o644,
            b"source preimage",
            "applied",
        )
        state = _state(
            package_id=self.manifest.package.id,
            package_version="26.07.26.1",
            patch_ledger=(),
            source_patches=(entry,),
        )
        validate_source_state(
            state,
            self.manifest.install.source_patches,
            upgrade_sources=self.envelope,
            expected_firmware=variant.firmware,
        )
        for changed_entry in (
            replace(entry, destination="klippy/extras/unknown.py"),
            replace(entry, firmware="01.99.99.99"),
            replace(entry, desired_sha256="f" * 64),
        ):
            with self.subTest(entry=changed_entry):
                with self.assertRaises(SourcePatchError):
                    validate_source_state(
                        replace(state, source_patches=(changed_entry,)),
                        self.manifest.install.source_patches,
                        upgrade_sources=self.envelope,
                        expected_firmware=variant.firmware,
                    )
    def test_ordinary_version_bump_leaves_cumulative_envelope_unchanged(self) -> None:
        module = _load_version_bump_module()
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            for relative in (
                "installer/package.yaml",
                "installer/supported_upgrade_sources.yaml",
                "installer/klipper/macros/globals.cfg",
            ):
                (root / relative).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(REPO_ROOT / relative, root / relative)
            envelope_path = root / "installer/supported_upgrade_sources.yaml"
            before = envelope_path.read_bytes()

            changed = module.bump_version(root, "99.01.01.1")

            self.assertEqual(
                changed,
                ["installer/package.yaml", "installer/klipper/macros/globals.cfg"],
            )
            self.assertEqual(envelope_path.read_bytes(), before)


class InstalledStateFileTests(unittest.TestCase):
    """The installed state is JSON in config/vo_state.json, with the same text in config/vo_state.yaml. Releases before
    26.12.06.1 read only the YAML copy, with their pure-Python YAML parser, which took about 3 s a read on the printers.
    Their install, uninstall, and restore read it, and so does their update check, again after it ran this release's
    installer (by its own name for it, or by the new package.yaml's). Run by hand, their uninstall removes only the copy,
    and their install writes only the copy."""

    def setUp(self) -> None:
        self.manifest = load_manifest(REPO_ROOT / "installer/package.yaml")
        self.envelope = load_supported_upgrade_sources(REPO_ROOT / "installer/supported_upgrade_sources.yaml")
        self.printer_root, self.paths = _runtime_paths()
        self.record = self.printer_root / self.manifest.state_file
        self.copy = copy_path(self.record)

    def install(self) -> None:
        run_install(self.paths, self.manifest, PlainReporter(io.StringIO()),
                    urlopen=moonraker_urlopen(saved_variables_path=self.printer_root / "config/saved_variables.cfg"))

    def uninstall(self) -> None:
        run_uninstall(self.paths, self.manifest, self.envelope, PlainReporter(io.StringIO()),
                      input_stream=io.StringIO("Y\nN\n"), urlopen=moonraker_urlopen())

    def test_an_install_writes_the_record_and_the_copy_earlier_releases_read(self) -> None:
        self.install()
        data = self.record.read_bytes()
        self.assertEqual(self.copy.read_bytes(), data)
        self.assertEqual({path.stat().st_mode & 0o777 for path in (self.record, self.copy)}, {0o600})
        document = json.loads(data)
        self.assertEqual(yaml.safe_load(data.decode("utf-8")), document)
        self.assertEqual(document["package"]["version"], self.manifest.package.version)

    def test_every_state_reads_back_the_same_through_earlier_releases_yaml_parser(self) -> None:
        # QIDI's macro text in the patch ledger is Chinese; files and the host can carry any character.
        rng = random.Random(20261208)
        risky = ((0, 0x250), (0x2000, 0x2100), (0xd7f0, 0xd800), (0xe000, 0xe010), (0xfff0, 0x10000),
                 (0x10000, 0x110000))

        def text(length: int) -> str:
            return "".join(chr(rng.randrange(*rng.choice(risky))) for _ in range(length))

        documents = [{"text": "执行 M84：正在重置归零状态标志位... 🙂", "big": 2 ** 70, "flags": [True, False, None]},
                     {"k" * 1022: "the longest key that parser reads"}]
        documents += [{text(5): [text(30), {text(3): text(10)}], text(4): -(10 ** 20), "": ""} for _ in range(500)]
        for document in documents:
            rendered = render_state(document)
            rendered.encode("utf-8")
            self.assertEqual(json.loads(rendered), document)
            self.assertEqual(yaml.safe_load(rendered), document)
        # What that parser can't read back is refused before anything is written.
        for refused in ({"fraction": 0.5}, {"nested": [{"exponent": 1e20}]}, {"k" * 1023: 1}, {"half": "\ud800"},
                        {1: "not a string key"}, {"bytes": b"x"}):
            with self.subTest(refused=str(refused)[:40]):
                with self.assertRaises(StateValidationError):
                    render_state(refused)

    def test_the_yaml_copy_decides_which_state_counts(self) -> None:
        self.install()
        current = self.record.read_bytes()
        # A release before 26.12.06.1 wrote the copy last, after a downgrade. Its state counts until a write of this
        # release puts it in both files.
        as_earlier_releases_wrote_state(self.record)
        self.record.write_bytes(current)
        older = self.copy.read_text(encoding="utf-8").replace(
            f"version: {self.manifest.package.version}", "version: 26.12.03.2")
        self.assertNotEqual(older, self.copy.read_text(encoding="utf-8"))
        self.copy.write_text(older, encoding="utf-8")
        self.assertEqual(load_installed_state(self.record).package_version, "26.12.03.2")
        self.assertEqual(auto_update.installed_release(self.paths), "26.12.03.2")
        self.assertTrue(write_installed_state(self.record, load_installed_state(self.record)))
        self.assertEqual(self.record.read_bytes(), self.copy.read_bytes())
        self.assertEqual(json.loads(self.record.read_bytes())["package"]["version"], "26.12.03.2")
        # A run stopped between the copy and the record leaves the newer copy, which counts.
        state = load_installed_state(self.record)
        written = []

        def stops_after_the_copy(path, text, **kwargs):
            if written:
                raise OSError("power cut")
            written.append(path)
            atomic_write_text(path, text, **kwargs)

        with mock.patch("installer.runtime.state_file.atomic_write_text", stops_after_the_copy):
            with self.assertRaises(OSError):
                write_installed_state(self.record, replace(state, package_version="26.12.06.9"))
        self.assertEqual(written, [self.copy])
        self.assertEqual(load_installed_state(self.record).package_version, "26.12.06.9")
        # A later release may leave a pointer to the record in the copy.
        write_installed_state(self.record, state)
        self.copy.write_text(json.dumps({"schema_version": 2, "record_file": "config/vo_state.json"}), encoding="utf-8")
        self.assertEqual(load_installed_state(self.record).package_version, "26.12.03.2")
        self.record.unlink()
        with self.assertRaises(StateValidationError):
            load_installed_state(self.record)
        # An earlier release's uninstall removed only the copy. There is no state, and the record left over goes.
        self.copy.write_bytes(current)
        self.record.write_bytes(current)
        self.uninstall()
        self.record.write_bytes(current)
        self.assertFalse(state_present(self.record))
        self.assertIsNone(auto_update.installed_release(self.paths))
        self.uninstall()
        self.assertFalse(self.record.exists())

    def test_an_update_from_an_earlier_release_writes_both_files_from_its_state(self) -> None:
        self.install()
        as_earlier_releases_wrote_state(self.record)
        self.copy.write_text(self.copy.read_text(encoding="utf-8").replace(
            f"version: {self.manifest.package.version}", "version: 26.12.03.2"), encoding="utf-8")
        before = load_installed_state(self.record)
        self.install()
        after = load_installed_state(self.record)
        self.assertEqual(self.record.read_bytes(), self.copy.read_bytes())
        self.assertEqual(after.package_version, self.manifest.package.version)
        self.assertEqual([(entry.id, entry.expected) for entry in after.patch_ledger],
                         [(entry.id, entry.expected) for entry in before.patch_ledger])
        self.uninstall()
        self.assertFalse(self.record.exists() or self.copy.exists())

    def test_a_run_reads_the_state_once_and_leaves_an_unchanged_state_alone(self) -> None:
        # The hourly check read it four or five times, each a full YAML parse.
        self.install()
        state_file._LOADED.clear()  # as in a run of its own
        reads = []
        read = state_file._read

        def counted(path):
            reads.append(path.name)
            return read(path)

        with mock.patch("installer.runtime.state_file._read", counted):
            for _ in range(3):
                self.assertEqual(auto_update.installed_release(self.paths), self.manifest.package.version)
            self.assertEqual(sorted(reads), ["vo_state.json", "vo_state.yaml"])
            before = [(path.stat().st_ino, path.stat().st_mtime_ns) for path in (self.record, self.copy)]
            self.assertFalse(write_installed_state(self.record, load_installed_state(self.record)))
            self.assertEqual([(path.stat().st_ino, path.stat().st_mtime_ns) for path in (self.record, self.copy)],
                             before)
            # A file replaced since is read again.
            self.copy.write_text(self.copy.read_text(encoding="utf-8"), encoding="utf-8")
            self.assertEqual(auto_update.installed_release(self.paths), self.manifest.package.version)
            self.assertEqual(len(reads), 4)

    def test_printer_details_and_the_docs_block_read_the_state_of_every_release(self) -> None:
        docs = (REPO_ROOT / "docs/troubleshooting.md").read_text(encoding="utf-8")
        block = docs.split("python3 - <<'PY'\n", 1)[1].split("\nPY\n", 1)[0]
        self.install()
        current, version = self.record.read_bytes(), self.manifest.package.version
        installed_at = json.loads(current)["installed_at"]
        as_earlier_releases_wrote_state(self.record)
        earlier = self.copy.read_bytes()
        pointer = json.dumps({"schema_version": 2, "record_file": "config/vo_state.json"}).encode("utf-8")
        cases = {
            "this release": ({"vo_state.json": current, "vo_state.yaml": current}, f"{version} installed {installed_at}"),
            "an earlier release": ({"vo_state.yaml": earlier}, f"{version} installed {installed_at}"),
            "a later release's pointer": ({"vo_state.json": current, "vo_state.yaml": pointer},
                                          f"{version} installed {installed_at}"),
            "a record without its copy": ({"vo_state.json": current}, "not installed"),
            "nothing": ({}, "not installed"),
        }
        for name, (files, expected) in cases.items():
            with self.subTest(name):
                home = temp_path("vo-printer-details-")
                config = home / "printer_data/config"
                config.mkdir(parents=True)
                for file_name, data in files.items():
                    (config / file_name).write_bytes(data)
                paths = types.SimpleNamespace(printer_data_root=home / "printer_data", config_root=config,
                                              firmware_manifest_path=home / "none.json")
                self.assertEqual(board_firmware.printer_details(paths).splitlines()[0], f"Valve Oil: {expected}")
                printed = subprocess.run([sys.executable, "-I", "-c", block], env={"HOME": str(home), "PATH": "/usr/bin:/bin"},
                                         capture_output=True, text=True, timeout=60).stdout
                self.assertEqual(printed.splitlines()[0], f"Valve Oil: {expected}")
        # Without Klipper's answer the boards' firmware is unknown; with it, a board on Valve Oil's build says so, which
        # the manifest's QIDI versions don't.
        self.assertIn("Boards running: unknown", board_firmware.printer_details(paths).splitlines())
        answer = {"result": {"status": {"mcu": {"mcu_version": "02.01.01.12-valve-oil.1"},
                                        "mcu THR": {"mcu_version": "02.02.01.08-valve-oil.1"},
                                        "mcu mcu_box2": {"mcu_version": "02.03.01.21-valve-oil.5"}}}}
        (paths.config_root / "box.cfg").write_text("[mcu mcu_box1]\nserial: x\n[mcu mcu_box2]\n", encoding="utf-8")
        asked = []

        def urlopen(url, timeout):
            asked.append(url)
            return io.BytesIO(json.dumps(answer).encode())

        paths.moonraker_url = "http://moonraker.invalid/printer/objects/query"
        details = board_firmware.printer_details(paths, urlopen=urlopen)
        # A Box Klipper didn't answer for is left out.
        self.assertIn("Boards running: MCU 02.01.01.12-valve-oil.1, THR 02.02.01.08-valve-oil.1, "
                      "BOX2 02.03.01.21-valve-oil.5", details.splitlines())
        self.assertEqual(asked, ["http://moonraker.invalid/printer/objects/query?mcu=mcu_version&mcu%20THR=mcu_version"
                                 "&mcu%20mcu_box1=mcu_version&mcu%20mcu_box2=mcu_version"])


def _state(
    *, package_id: str, package_version: str, patch_ledger, source_patches=()
) -> InstalledState:
    return InstalledState(
        schema_version=1,
        package_id=package_id,
        package_version=package_version,
        runtime_firmware="01.01.06.03",
        backup_label="test",
        installed_at="2026-01-01T00:00:00Z",
        managed_tree=ManagedTreeState("config/vo-macros", ()),
        patch_ledger=patch_ledger,
        source_patches=source_patches,
    )


def _runtime_paths():
    printer_root = copy_base_runtime()
    (printer_root / "firmware_manifest.json").write_text(
        json.dumps({"SOC": {"version": "01.01.06.03"}}), encoding="utf-8"
    )
    paths = resolve_runtime_paths(
        bundle_root=REPO_ROOT,
        environ=build_env(
            printer_root,
            moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats",
        ),
    )
    return printer_root, paths


def _load_version_bump_module():
    return load_source("version_bump", REPO_ROOT / "scripts/bump_installer_version.py")
