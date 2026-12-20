#!/usr/bin/env python3
"""Run the checks for what changed since a base commit, as CI does.

Each changed path picks the checks in CHECKS whose paths match it. A path that no check covers fails the run:
add it to a check's paths, or to UNCHECKED when nothing beyond the checks every change runs applies to it.
`--all` runs every check, and `--plan` lists what would run and why without running it. `--only` and `--skip` narrow
the chosen checks, so CI can run a slow one on a runner of its own; only a run without `--only` fails on uncovered paths.

Checks run in parallel, except those sharing a lane, and each check's output prints when it ends. `--jobs 1` runs
them one at a time with their output as it happens.
"""
from __future__ import annotations

import argparse
import fnmatch
import os
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO_ROOT / "scripts"))

from build_installer_bundle import ALLOWED_DIRECTORIES, ALLOWED_FILES  # noqa: E402

PY = sys.executable
# The firmware checks need firmware/check-requirements.txt, which firmware/README.md installs into .venv-thr.
FIRMWARE_VENV_PY = REPO_ROOT / ".venv-thr/bin/python"
FIRMWARE_PY = str(FIRMWARE_VENV_PY) if FIRMWARE_VENV_PY.exists() else PY
# What the release bundle is built from (check_installer_known_versions.py's BUNDLE_SOURCES).
BUNDLE_SOURCES = (*ALLOWED_FILES, *(f"{directory}/" for directory in ALLOWED_DIRECTORIES), "ui/")


@dataclass(frozen=True)
class Check:
    name: str
    command: tuple[str, ...]
    paths: tuple[str, ...] = ()  # "dir/" matches everything under it; anything else is an fnmatch pattern
    ignore: tuple[str, ...] = ()  # patterns, as in paths, for changes under paths this check doesn't read
    always: bool = False
    needs: tuple[str, ...] = ()  # toolchains CI sets up first: node, openspec, firmware, bundle, rust
    cwd: str = "."
    lane: str = ""  # checks in the same lane run one after another; each other check runs alongside them
    # Tests that wait in real time, as the interface tests do, flake when starved of CPU. With other checks alongside,
    # every check without this runs under `nice`, so these are scheduled first.
    real_time: bool = False


CHECKS = (
    Check("identifiers", (PY, "scripts/check_identifiers.py"), always=True),
    Check("docs", (PY, "scripts/check_docs.py"), always=True,
          paths=("*.md", ".github/ISSUE_TEMPLATE/", "scripts/check_docs.py")),
    Check("changelog", (PY, "scripts/check_changelog.py"), always=True,
          paths=("CHANGELOG.md", "scripts/check_changelog.py")),
    Check("core-tests", (PY, "scripts/run_installer_core_tests.py"),
          paths=("installer/", "klipper/", "chelper/", "config/", "orcaslicer_gcode/", "qidistudio_gcode/",
                 "openspec/contracts/", "scripts/box_trace/", "scripts/xy_lag_trace/", "scripts/check_gcode_paths.py",
                 "scripts/run_installer_core_tests.py",
                 # The safety check itself (scripts/check_safety.py) is the maintainer's to run by hand, never here; its
                 # unit tests (installer/tests/safety/) run with the core tests.
                 "scripts/check_safety.py",
                 "scripts/klipper_macro_source.py", "scripts/bump_installer_version.py", "scripts/build_*_firmware.py",
                 "scripts/flash_*_firmware.py", "scripts/check_klippy_log.py", "scripts/generate_filament_catalog.py",
                 "scripts/klipper_debug_read.py", "scripts/capture_board_firmware.py",
                 "scripts/printer_survey/")),
    # Each command that can end a print checks for one first, in the installer and in Valve Oil's services (installer-core,
    # "Nothing Valve Oil runs ends a print"). The Rust services change without the core tests running.
    Check("print-disruption", (PY, "scripts/check_print_disruption.py"),
          paths=("installer/runtime/", "installer/system/", "rust/vo-services/src/", "rust/crates/",
                 "scripts/check_print_disruption.py")),
    # Each Klipper background actor that acts says what it checks first (openspec/contracts/safety/README.md).
    Check("actors", (PY, "scripts/check_actors.py"), paths=("installer/klipper/", "scripts/check_actors.py")),
    Check("known-versions", (PY, "scripts/check_installer_known_versions.py"),
          paths=(*BUNDLE_SOURCES, "CHANGELOG.md", "README.md", "scripts/check_installer_known_versions.py",
                 "scripts/bump_installer_version.py", "scripts/build_installer_bundle.py")),
    # Earlier releases' updaters load the new package.yaml, and read the installed state, with their own code.
    Check("release-manifests", (PY, "scripts/check_release_manifest_loads.py"),
          paths=("installer/package.yaml", "installer/runtime/state_file.py", "scripts/check_release_manifest_loads.py")),
    Check("stock-config", (PY, "scripts/check_stock_config.py"),
          paths=("config/", "installer/stock/", "openspec/contracts/stock-config.json",
                 "scripts/check_stock_config.py")),
    Check("klipper-format", (PY, "scripts/format_klipper_configs.py", "--check", "--diff"),
          paths=("installer/klipper/*.cfg", "scripts/format_klipper_configs.py")),
    Check("slicer-macros", (PY, "scripts/check_slicer_macros.py"),
          paths=("orcaslicer_gcode/", "qidistudio_gcode/", "installer/klipper/", "scripts/check_slicer_macros.py")),
    Check("bundle", (PY, "scripts/build_installer_bundle.py", "--output-dir", "dist", "--channel", "release",
                     "--smoke-test", "--usb-image", "--usb-stub-qidi"),
          # QIDI's target packages are stood in for; their pins are checked when a release builds the image.
          paths=(*BUNDLE_SOURCES, "installer/release/", "installer/usb/", "scripts/build_installer_bundle.py",
                 "scripts/smoke_test_installer_bundle.py", "scripts/usb_drive_image.py",
                 "scripts/render_touchscreen_images.py", "scripts/fonts/", "scripts/thr_bootloaders.py",
                 "scripts/klipper_debug_read.py", "scripts/build_kernel_modules.py", "scripts/build_klipper_chelper.py",
                 "scripts/lock_addon.py", "scripts/vo_cache.py"),
          # Building the bundle runs Valve Oil UI's npm ci, tests, typecheck, and build.
          needs=("node", "bundle")),
    Check("openspec", ("openspec", "validate", "--all", "--strict"), paths=("openspec/",), needs=("openspec",)),
    Check("spec-size", (PY, "scripts/check_spec_size.py"), paths=("openspec/specs/", "scripts/check_spec_size.py")),
    # vo-services and vo_klippy.so: their source, unit and interface tests, license notices, and the committed builds.
    # CI runs it on an arm64 runner of its own, where the build's container runs natively.
    Check("rust", (PY, "scripts/check_vo_services.py"),
          paths=("rust/", "installer/system/vo_services/", "installer/system/klipper_tree/vo_klippy.so",
                 "installer/tests/interface/", "scripts/build_vo_services.py",
                 "scripts/check_vo_services.py", "scripts/rust_licenses.py", "scripts/shaketune_reference.py",
                 "scripts/phase_correction_*.py", "scripts/chopper_tuning_*.py",
                 # The Klipper code the library tests cross-check vo_klippy.so against (LIBRARY_TESTS there).
                 "klipper/klippy/vo_klippy.py", "klipper/klippy/toolhead.py", "klipper/klippy/extras/bulk_sensor.py",
                 "klipper/klippy/extras/lis2dw.py", "klipper/klippy/extras/resonance_tester.py",
                 "installer/tests/klipper/test_*_native.py",
                 "LICENSES/vo-services-crates.txt",
                 # Built into the VO screen.
                 "scripts/fonts/Montserrat-VF.ttf", "scripts/fonts/NotoSansSC-VF.ttf", "scripts/fonts/MPLUS1-VF.ttf", "ui/public/favicon.svg",
                 "ui/public/valve-tag-mark.svg"),
          # Nothing builds or tests rust/'s Markdown, which the docs check covers.
          ignore=("*.md",), needs=("rust",), real_time=True),
    Check("firmware", (FIRMWARE_PY, "scripts/check_firmware.py"),
          paths=("firmware/", "scripts/build_*_firmware.py", "scripts/check_*_firmware.py",
                 "scripts/flash_*_firmware.py", "scripts/check_thr_flashing.py", "scripts/thr_bootloaders.py",
                 "scripts/generate_box_firmware_manifest.py", "scripts/check_firmware.py", "scripts/vo_cache.py"),
          needs=("firmware",)),
)

# A change to how checks are chosen or run runs every check.
RUN_ALL = ("scripts/check_changed.py", ".github/workflows/check-changed.yml")

# Paths that need nothing beyond the checks every change runs.
UNCHECKED = (".agents/", ".claude/skills", ".github/", "kernel/", ".gitignore", ".gitattributes",
             # Checks every change runs, and tools run by hand or by a workflow of their own.
             "scripts/check_changed.py", "scripts/check_identifiers.py", "scripts/build_rescue_kit.py",
             "scripts/support_bundle_reminder.py", "scripts/build_copy_dry_run.sh", "scripts/measure_vo_services.sh",
             # Needs a THR bootloader backup, so it's run by hand (AGENTS.md).
             "scripts/check_thr_recovery.py")


def matches(path: str, pattern: str) -> bool:
    if pattern.endswith("/"):
        return path.startswith(pattern)
    if pattern.startswith("*") and "/" not in pattern:
        return fnmatch.fnmatchcase(path.rsplit("/", 1)[-1], pattern)  # "*.md" in any folder
    return fnmatch.fnmatchcase(path, pattern)  # "*" also crosses "/"


def git(*args: str) -> list[str]:
    out = subprocess.run(["git", *args], cwd=REPO_ROOT, check=True, capture_output=True, text=True).stdout
    return [line for line in out.splitlines() if line]


def changed_paths(base: str) -> list[str]:
    merge_base = git("merge-base", base, "HEAD")[0]
    paths = set(git("diff", "--name-only", merge_base))  # committed and uncommitted changes
    paths |= set(git("ls-files", "--others", "--exclude-standard"))
    return sorted(paths)


def plan(paths: list[str], run_all: bool) -> tuple[dict[str, list[str]], list[str]]:
    """Each check to run with the paths that chose it, and the paths no check covers."""
    chosen: dict[str, list[str]] = {}
    uncovered = []
    for check in CHECKS:
        if run_all or check.always:
            chosen[check.name] = ["every check" if run_all else "every change"]
    for path in paths:
        hits = [check for check in CHECKS if any(matches(path, pattern) for pattern in check.paths)
                and not any(matches(path, pattern) for pattern in check.ignore)]
        for check in hits:
            chosen.setdefault(check.name, []).append(path)
        if not hits and not any(matches(path, pattern) for pattern in UNCHECKED):
            uncovered.append(path)
    ordered = {check.name: chosen[check.name] for check in CHECKS if check.name in chosen}
    return ordered, uncovered


def run_check(check: Check, capture: bool, yield_cpu: bool = False) -> tuple[int, str, float]:
    started = time.monotonic()
    command = check.command
    if yield_cpu and not check.real_time and shutil.which("nice"):
        command = ("nice", "-n", "10", *command)
    result = subprocess.run(command, cwd=REPO_ROOT / check.cwd, check=False, text=True,
                            stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE if capture else None,
                            stderr=subprocess.STDOUT if capture else None)
    return result.returncode, result.stdout or "", time.monotonic() - started


def run_lane(checks: list[Check], capture: bool, yield_cpu: bool) -> list[tuple[Check, int, str, float]]:
    return [(check, *run_check(check, capture, yield_cpu)) for check in checks]


def report(check: Check, returncode: int, output: str, took: float) -> None:
    grouped = "GITHUB_ACTIONS" in os.environ
    print(f"\n::group::{check.name}" if grouped else f"\n== {check.name}", flush=True)
    if output:
        print(output, end="" if output.endswith("\n") else "\n", flush=True)
    if grouped:
        print("::endgroup::")
    print(f"{check.name}: {'passed' if returncode == 0 else 'FAILED'} in {took:.0f} s", flush=True)


def run_checks(checks: list[Check], jobs: int) -> list[str]:
    """Run the checks, lanes in parallel, and return the names of those that failed."""
    if jobs <= 1:
        results = []
        for check in checks:
            print(f"\n== {check.name}", flush=True)
            returncode, _, took = run_check(check, capture=False)
            print(f"{check.name}: {'passed' if returncode == 0 else 'FAILED'} in {took:.0f} s", flush=True)
            results.append((check, returncode))
        return [check.name for check, returncode in results if returncode]
    lanes: dict[str, list[Check]] = {}
    for check in checks:
        lanes.setdefault(check.lane or check.name, []).append(check)
    print(f"\nRunning {', '.join(check.name for check in checks)}", flush=True)
    returncodes = {}
    yield_cpu = any(check.real_time for check in checks) and len(lanes) > 1
    with ThreadPoolExecutor(max_workers=min(jobs, len(lanes))) as pool:
        for future in as_completed([pool.submit(run_lane, lane, True, yield_cpu) for lane in lanes.values()]):
            for check, returncode, output, took in future.result():
                report(check, returncode, output, took)
                returncodes[check.name] = returncode
    return [check.name for check in checks if returncodes[check.name]]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--base", default="origin/dev", help="compare with this commit (default: origin/dev)")
    parser.add_argument("--all", action="store_true", help="run every check")
    parser.add_argument("--plan", action="store_true", help="list the checks and why, without running them")
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1,
                        help="lanes of checks to run at once (default: one per CPU); 1 shows output as it happens")
    parser.add_argument("--only", action="append", default=[], metavar="CHECK",
                        help="run only this check if it is chosen (repeatable); uncovered paths are left to other runs")
    parser.add_argument("--skip", action="append", default=[], metavar="CHECK",
                        help="don't run this check (repeatable)")
    parser.add_argument("--github-output", metavar="FILE",
                        help="with --plan, write whether any check runs (run=true) and the toolchains the checks "
                             "need (node=true, ...) to FILE")
    args = parser.parse_args(argv)
    by_name = {check.name: check for check in CHECKS}
    unknown = sorted(set(args.only + args.skip) - set(by_name))
    if unknown:
        parser.error(f"no check named {', '.join(unknown)}")

    paths = [] if args.all else changed_paths(args.base)
    run_all = args.all or any(path in RUN_ALL for path in paths)
    chosen, uncovered = plan(paths, run_all)
    chosen = {name: reasons for name, reasons in chosen.items()
              if (not args.only or name in args.only) and name not in args.skip}
    if args.only:
        uncovered = []
    for name, reasons in chosen.items():
        shown = ", ".join(reasons[:3]) + (f", and {len(reasons) - 3} more" if len(reasons) > 3 else "")
        print(f"{name}: {shown}")
    if uncovered:
        print(f"\nNo check covers {len(uncovered)} changed path(s):", file=sys.stderr)
        for path in uncovered:
            print(f"  {path}", file=sys.stderr)
        print("Add each to a check's paths in scripts/check_changed.py, or to UNCHECKED there when only the "
              "checks every change runs apply to it.", file=sys.stderr)
    if args.github_output:
        needs = {need for name in chosen for need in by_name[name].needs}
        with open(args.github_output, "a", encoding="utf-8") as out:
            out.write(f"run={'true' if chosen else 'false'}\n")
            for need in ("node", "openspec", "firmware", "bundle", "rust"):
                out.write(f"{need}={'true' if need in needs else 'false'}\n")
    if args.plan:
        return 1 if uncovered else 0
    if not chosen:
        print("No checks to run.")
        return 1 if uncovered else 0

    failed = run_checks([by_name[name] for name in chosen], args.jobs)
    if failed or uncovered:
        if failed:
            print(f"\nFailed: {', '.join(failed)}", file=sys.stderr)
        return 1
    print("\nAll checks passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
