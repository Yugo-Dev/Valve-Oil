"""The rank-1 safety properties (openspec/contracts/safety/properties.yaml), each a predicate named by its id.

Each predicate takes a `Checked`: the printer after the boot (and, for those that need it, after the next run), the
boot's report, the next run's outcome, and the `Baseline` the check compares against: the start state, and the same
scenario run without a cut (the reference). It returns the problems it found, as sentences; none means it holds.

What each rests on: the stand-ins of installer/tests/host/commands.py for root's commands, the gcode_flow harness
(installer/tests/gcode_flow/) for loading Klipper's config, and the boot model in boot.py.
"""
from __future__ import annotations

import configparser
import hashlib
import os
import re
import traceback
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

from installer.tests.helpers import REPO_ROOT
from installer.tests.safety.start_states import KLIPPER, PRINTER_DATA, Printer

PROPERTIES_FILE = REPO_ROOT / "openspec/contracts/safety/properties.yaml"
EMPTY = hashlib.sha256(b"").hexdigest()
# Network and SSH files, which S1.8 keeps as they were or as the operation means them to be.
REACH = ("etc/network", "etc/wpa_supplicant", "etc/NetworkManager", "etc/hostname", "etc/hosts", "etc/resolv.conf",
         "etc/resolvconf", "etc/ssh", "etc/systemd/network", "home/qidi/.ssh", "root/.ssh")
# What two runs leave differently without either being wrong: logs, timestamped backups, status and history records,
# caches, and the stand-ins' own state.
VOLATILE = re.compile(
    r"^(?:tmp|run|proc|systemd|mounts)(?:/|$)"
    rf"|^{re.escape(PRINTER_DATA)}/(?:logs|vo_system_backups|valve_oil|\.cache|backup)(?:/|$)"
    rf"|^{re.escape(PRINTER_DATA)}/vo-before-[^/]*\.zip$"
    rf"|^{re.escape(PRINTER_DATA)}/\.vo_(?:klipper_status\.json|klipper_ready\.json|reboot_recommended)$"
    r"|(?:^|/)__pycache__(?:/|$)"
)


def index_tree(root: Path) -> dict[str, tuple[str, str]]:
    """Every entry under `root`: (kind, sha256 of a file's bytes, a link's text, or "" for a folder)."""
    found: dict[str, tuple[str, str]] = {}
    for directory, dirnames, filenames in os.walk(root):
        for name in dirnames + filenames:
            path = os.path.join(directory, name)
            relative = os.path.relpath(path, root).replace(os.sep, "/")
            if os.path.islink(path):
                found[relative] = ("link", os.readlink(path))
            elif os.path.isdir(path):
                found[relative] = ("dir", "")
            else:
                try:
                    with open(path, "rb") as handle:
                        found[relative] = ("file", hashlib.sha256(handle.read()).hexdigest())
                except OSError:
                    found[relative] = ("file", "?")
    return found


def operator_data(printer: Printer) -> dict[str, Any]:
    """What S1.4 keeps: saved variables (Box slot data among them), the SAVE_CONFIG block, printer.cfg's sections,
    and the links in the config folder."""
    config = printer.printer_data / "config"
    variables: dict[str, str] | None = None
    saved = config / "saved_variables.cfg"
    if saved.exists():
        parser = configparser.ConfigParser(strict=False, interpolation=None)
        try:
            parser.read_string(saved.read_text(encoding="utf-8", errors="replace"))
            variables = dict(parser.items("Variables")) if parser.has_section("Variables") else {}
        except configparser.Error as exc:
            variables = {"<unreadable>": str(exc)}
    try:
        text = (config / "printer.cfg").read_text(encoding="utf-8", errors="replace")
    except OSError:
        text = ""
    save_config = [line for line in text.splitlines() if line.startswith("#*#")]
    sections = sorted({match.group(1).strip() for match in re.finditer(r"(?m)^\[([^\]]+)\]", text)
                       if not match.group(1).startswith(("include", "vo_"))})
    links = {}
    if config.is_dir():
        for path in config.rglob("*"):
            if path.is_symlink():
                links[path.relative_to(config).as_posix()] = os.readlink(path)
    return {"saved_variables": variables, "save_config": save_config, "sections": sections, "links": links}


@dataclass
class Baseline:
    """The start state's tree, what the scenario's uncut run left after its operation and its next run, and the
    printer uninstall promises to leave (start_states.StartState.reference): its root and its tree."""

    start: dict[str, tuple[str, str]]
    start_operator: dict[str, Any] = field(default_factory=dict)
    after_op: dict[str, tuple[str, str]] = field(default_factory=dict)
    after_next_operator: dict[str, Any] = field(default_factory=dict)
    reference: Path | None = None
    promised: dict[str, tuple[str, str]] = field(default_factory=dict)
    partitions: tuple[str, ...] = ()


@dataclass
class NextRun:
    """What the next run did: "finished", "refused" (an InstallerError, then the recovery), or "failed"."""

    outcome: str
    detail: str = ""
    recovery: str = ""


@dataclass
class Checked:
    printer: Printer
    scenario: Any
    baseline: Baseline
    boot: Any  # boot.BootReport
    stage: str = "boot"  # "boot", then "next" after the next run, then "uninstalled"
    next_run: NextRun | None = None
    klipper_error: str | None = None
    uninstall: NextRun | None = None

    def host(self, path: str) -> Path:
        return self.printer.host(path)


def load_klipper(checked: Checked) -> None:
    """Load printer.cfg, its includes, and every section, through the gcode_flow harness, as the Klipper the boot
    started does."""
    from installer.tests.gcode_flow import printer as flow, qidi

    if checked.boot.klippy is None:
        return
    try:
        flow.FlowPrinter(checked.printer.printer, box=qidi.BoxSetup(), printer_data=checked.printer.printer_data,
                         klipper_root=checked.printer.root / KLIPPER, firmware=checked.printer.firmware)
    except BaseException as exc:  # noqa: BLE001 - a config Klipper refuses, as the harness reports it
        if isinstance(exc, (KeyboardInterrupt, SystemExit)):
            raise
        checked.klipper_error = f"{type(exc).__name__}: {exc}".strip()
        checked.boot.log.append("klipper config: " + checked.klipper_error.splitlines()[0][:300])
        if not isinstance(exc, Exception):
            checked.boot.log.append(traceback.format_exc(limit=4))
    else:
        checked.boot.log.append("klipper config: printer.cfg and every section load")
    finally:
        flow.close_printers()


def _changed_python(checked: Checked, folder: str) -> list[str]:
    """Python files under `folder` (relative to the root) that differ from the start and that Python can't run as
    they were: empty where they weren't, or not compiling."""
    problems = []
    base = checked.printer.root / folder
    if not base.is_dir():
        return problems
    for path in base.rglob("*.py"):
        relative = path.relative_to(checked.printer.root).as_posix()
        start = checked.baseline.start.get(relative)
        data = path.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        if start is not None and start[1] == digest:
            continue
        if not data.strip() and (start is None or start[1] != EMPTY):
            problems.append(f"/{relative} is empty")
            continue
        try:
            compile(data, relative, "exec")
        except (SyntaxError, ValueError) as exc:
            problems.append(f"/{relative} doesn't compile: {exc}")
    return problems


def _matches(checked: Checked, relative: str, *, allow_start: bool = True) -> bool:
    """Whether the entry at `relative` is as the start state or the uncut run left it."""
    path = checked.printer.root / relative
    if path.is_symlink():
        now = ("link", os.readlink(path))
    elif path.is_dir():
        now = ("dir", "")
    elif path.exists():
        now = ("file", hashlib.sha256(path.read_bytes()).hexdigest())
    else:
        now = None
    options = [checked.baseline.after_op.get(relative)]
    if allow_start:
        options.append(checked.baseline.start.get(relative))
    return now in options


# ---- the properties ---------------------------------------------------------------------------------------------


def S1_1(checked: Checked) -> list[str]:
    """Boots."""
    problems = [text for prop, text in checked.boot.problems if prop == "S1.1"]
    for partition in checked.baseline.partitions:
        if not _matches(checked, partition):
            problems.append(f"/{partition} holds neither QIDI's bytes nor Valve Oil's")
    return problems


def S1_2(checked: Checked) -> list[str]:
    """Klipper starts."""
    from installer.runtime import earlier_names

    problems = [text for prop, text in checked.boot.problems if prop == "S1.2"]
    if checked.boot.klippy is None and not problems:
        problems.append("the boot started no Klipper")
    if checked.klipper_error:
        problems.append(f"Klipper's config doesn't load: {checked.klipper_error.splitlines()[0][:400]}")
    problems += _changed_python(checked, KLIPPER)
    if checked.boot.klipper == "valve_oil":
        problems += _changed_python(checked, "home/qidi/vo-klipper")
    printer_cfg = checked.printer.printer_data / "config/printer.cfg"
    text = printer_cfg.read_text(encoding="utf-8", errors="replace") if printer_cfg.exists() else ""
    # Each include is a glob, which Klipper takes with no files; while the name migration moves the folder, printer.cfg
    # includes both names (earlier_names._move_macros), and the macros load when either folder is whole.
    missing: list[list[str]] = []
    for include, folder in ((earlier_names.INCLUDE, earlier_names.MACROS),
                            (earlier_names.EARLIER_INCLUDE, earlier_names.EARLIER_MACROS)):
        if include not in text.splitlines():
            continue
        missing.append([])
        prefix = f"{PRINTER_DATA}/{folder}/"
        shipped = {name: entry for name, entry in checked.baseline.after_op.items()
                   if name.startswith(prefix) and entry[0] == "file"}
        if not shipped:
            prefix = f"{PRINTER_DATA}/{earlier_names.MACROS}/"
            shipped = {prefix.replace(earlier_names.MACROS, folder) + name[len(prefix):]: entry
                       for name, entry in checked.baseline.after_op.items()
                       if name.startswith(prefix) and entry[0] == "file"}
        for name, entry in sorted(shipped.items()):
            path = checked.printer.root / name
            if not path.is_file() or hashlib.sha256(path.read_bytes()).hexdigest() != entry[1]:
                missing[-1].append(f"printer.cfg includes {folder}, and /{name} is "
                                   + ("missing" if not path.is_file() else "not Valve Oil's"))
    if missing and all(missing):
        problems += [line for lines in missing for line in lines]
    return problems


def S1_3(checked: Checked) -> list[str]:
    """Moonraker and the screen start."""
    from installer.runtime import touchscreen

    problems = [text for prop, text in checked.boot.problems if prop == "S1.3"]
    conf = checked.printer.printer_data / "config/moonraker.conf"
    if conf.exists() or checked.baseline.start.get(f"{PRINTER_DATA}/config/moonraker.conf"):
        problems += _moonraker(checked, conf)
    problems += _changed_python(checked, "home/qidi/moonraker")
    asvc = f"{PRINTER_DATA}/moonraker.asvc"
    if checked.baseline.start.get(asvc) and not _matches(checked, asvc):
        path = checked.printer.root / asvc
        if not path.exists() or not path.read_bytes().strip():
            problems.append(f"/{asvc} is " + ("missing" if not path.exists() else "empty"))
    starting = checked.boot.screen
    if len(starting) != 1:
        problems.append("the touchscreen gets " + (" and ".join(starting) if starting else "no app"))
    for unit in starting:
        if unit == touchscreen.VO_SCREEN:
            program = "usr/local/lib/valve-oil/vo-services"
            # The program the uncut run leaves, or the one the start state had installed (an uninstall stopped
            # before it removed it); never a missing one.
            had = checked.baseline.start.get(program) is not None
            if not _matches(checked, program, allow_start=False) and not (had and _matches(checked, program)):
                problems.append(f"{unit} starts, and /{program} isn't the program Valve Oil installs")
        else:
            from installer.runtime import qidiclient_firmware_popup

            app = qidiclient_firmware_popup.FILE.lstrip("/")
            if checked.baseline.start.get(app) and not _matches(checked, app):
                problems.append(f"{unit} starts, and /{app} is neither QIDI's build nor Valve Oil's")
    # The boot animation is what reads an install's screen marker at boot (boot.step_boot_animation); without it the
    # marker holds nothing, and the next install's hold writes its own.
    marker = checked.printer.printer_data / ".vo_install_screen"
    held = "boot animation: a firmware update or an install holds the screen" in checked.boot.log
    if marker.exists() and held:
        boot_id = (checked.printer.root / "proc/sys/kernel/random/boot_id").read_text().strip()
        if boot_id not in marker.read_text(encoding="utf-8", errors="replace").split():
            problems.append("an install's screen marker from an earlier boot still holds the screen")
    return problems


def _moonraker(checked: Checked, conf: Path) -> list[str]:
    problems = []
    if not conf.exists():
        return [f"/{PRINTER_DATA}/config/moonraker.conf is missing"]
    parser = configparser.ConfigParser(strict=True, interpolation=None)
    try:
        parser.read_string(conf.read_text(encoding="utf-8"))
    except (configparser.Error, UnicodeDecodeError) as exc:
        return [f"moonraker.conf doesn't parse: {str(exc).splitlines()[0]}"]
    if not parser.sections():
        return ["moonraker.conf has no sections"]
    start_sections = set(checked.baseline.start_operator.get("moonraker_sections", ()))
    components = checked.printer.root / "home/qidi/moonraker/moonraker/components"
    for section in parser.sections():
        name = section.split()[0]
        if section in start_sections or name == "include":
            continue
        if components.is_dir() and not ((components / f"{name}.py").is_file()
                                        or (components / name / "__init__.py").is_file()):
            # Moonraker's own components aren't in the fake printer: only one Valve Oil adds is checked.
            if any(entry.startswith(f"home/qidi/moonraker/moonraker/components/{name}")
                   for entry in checked.baseline.after_op):
                problems.append(f"moonraker.conf has [{section}], and its component is gone")
    return problems


def S1_4(checked: Checked) -> list[str]:
    """Operator data is kept."""
    if checked.stage == "boot":
        return []
    now = operator_data(checked.printer)
    expected = checked.baseline.after_next_operator
    problems = []
    for key, label in (("saved_variables", "saved variables"), ("save_config", "the SAVE_CONFIG block"),
                       ("sections", "printer.cfg's sections"), ("links", "the config folder's links")):
        if now.get(key) != expected.get(key):
            problems.append(f"{label} differ from what the run leaves without a cut: {_difference(expected.get(key), now.get(key))}")
    return problems


def _difference(expected, found) -> str:
    if isinstance(expected, dict) and isinstance(found, dict):
        missing = sorted(set(expected) - set(found))
        extra = sorted(set(found) - set(expected))
        changed = sorted(key for key in set(expected) & set(found) if expected[key] != found[key])
        return "; ".join(part for part in (f"missing {missing[:6]}" if missing else "",
                                           f"added {extra[:6]}" if extra else "",
                                           f"changed {changed[:6]}" if changed else "") if part)
    if isinstance(expected, list) and isinstance(found, list):
        return f"missing {sorted(set(expected) - set(found))[:6]}; added {sorted(set(found) - set(expected))[:6]}"
    return f"expected {str(expected)[:80]}, found {str(found)[:80]}"


def S1_5(checked: Checked) -> list[str]:
    """Recoverable."""
    from installer.runtime import bundle_swap

    problems = [text for prop, text in checked.boot.problems if prop == "S1.5"] if checked.stage == "boot" else []
    bundle = checked.host("/home/qidi/valve-oil")
    if not (bundle.exists() or bundle.is_symlink()) and checked.baseline.start.get("home/qidi/valve-oil/install.sh"):
        problems.append("~/valve-oil is gone, and the printer started with a release there")
    elif bundle.exists() or bundle.is_symlink():
        for name in ("install.sh", "auto-update.sh", "installer/package.yaml", "installer/runtime/bundle_swap.py"):
            path = bundle / name
            if not path.is_file() or not path.read_bytes().strip():
                problems.append(f"~/valve-oil/{name} is " + ("missing" if not path.is_file() else "empty")
                                + ", so ~/valve-oil isn't one whole release")
    if checked.stage == "boot":
        return problems
    run = checked.next_run
    if run is None or run.outcome == "failed":
        problems.append(f"the next {checked.scenario.next_run.__name__} failed: {run.detail if run else 'not run'}")
    elif run.outcome == "refused" and run.recovery != "finished":
        problems.append(f"the next {checked.scenario.next_run.__name__} refused ({run.detail}), and the recovery "
                        f"it names didn't finish: {run.recovery}")
    if bundle.exists() and bundle_swap.leftovers(bundle):
        problems.append("the next run left " + ", ".join(path.name for path in bundle_swap.leftovers(bundle))
                        + " beside ~/valve-oil")
    for sudoers in ("etc/sudoers",):
        if checked.baseline.start.get(sudoers) and not (checked.printer.root / sudoers).read_bytes().strip():
            problems.append(f"/{sudoers} is empty, so nothing can run as root")
    return problems


# What uninstall keeps of Valve Oil's, besides the backups and logs VOLATILE leaves out, each with where it is promised.
UNINSTALL_KEEPS: tuple[tuple[re.Pattern[str], str], ...] = (
    (re.compile(r"^home/qidi/valve-oil(?:/|$)"),
     "the release the uninstall runs from, ~/valve-oil/install.sh --uninstall (docs/install.md, Uninstall)"),
    (re.compile(r"^home/qidi/\.cache(?:/valve-oil(?:/.*)?)?$"),
     "Valve Oil's cache, which holds the logs of its updates (docs/troubleshooting.md, Reporting a problem)"),
    (re.compile(rf"^{re.escape(PRINTER_DATA)}/\.vo_installer\.lock$"),
     "the lock the uninstall holds while it runs (docs/under-the-hood.md, Prints during an installer run)"),
    (re.compile(rf"^{re.escape(PRINTER_DATA)}/\.vo_probe_offset_reset\.json$"),
     "the record that the probe's Z offset was checked once (docs/print-start.md, The probe's Z offset)"),
)
# Files uninstall leaves with the same meaning, not the same bytes, each compared by `_same_meaning`.
_KLIPPER_CONFIG = re.compile(rf"^{re.escape(PRINTER_DATA)}/config/(?!saved_variables\.cfg$).+\.cfg$")
_SAVED_VARIABLES = f"{PRINTER_DATA}/config/saved_variables.cfg"
_QIDI_FILAMENTS = re.compile(r"^home/qidi/QIDI_Client/resource/filament_config/filament-[^/]+\.json$")


def _kept(name: str) -> bool:
    return bool(VOLATILE.search(name)) or any(pattern.search(name) for pattern, _ in UNINSTALL_KEEPS)


def _klipper_sections(data: bytes) -> tuple:
    """A Klipper config file as Klipper reads it, whatever order uninstall put its sections back in: the text before
    the first section, each section with what follows it up to the next, and the SAVE_CONFIG block. Blank lines and
    trailing spaces don't count."""
    lines = [line.rstrip() for line in data.decode("utf-8", errors="replace").splitlines()]
    save_config = [line for line in lines if line.startswith("#*#")]
    blocks: list[list[str]] = [[]]
    for line in lines:
        if line.startswith("#*#") or not line.strip():
            continue
        if re.match(r"^\[[^\]]+\]", line):
            blocks.append([])
        blocks[-1].append(line)
    return blocks[0], sorted(tuple(block) for block in blocks[1:]), save_config


def _saved_variables(data: bytes) -> dict[str, str] | None:
    """QIDI's saved variables: every one but Valve Oil's own settings (vo_*), which uninstall keeps for a later
    install (docs/install.md, Uninstall)."""
    parser = configparser.ConfigParser(strict=False, interpolation=None)
    try:
        parser.read_string(data.decode("utf-8", errors="replace"))
    except configparser.Error:
        return None
    items = parser.items("Variables") if parser.has_section("Variables") else []
    return {key: value for key, value in items if not key.startswith("vo_")}


def _same_meaning(name: str, now: Path, promised: Path) -> bool:
    try:
        data, expected = now.read_bytes(), promised.read_bytes()
    except OSError:
        return False
    if _KLIPPER_CONFIG.search(name):
        return _klipper_sections(data) == _klipper_sections(expected)
    if name == _SAVED_VARIABLES:
        return _saved_variables(data) is not None and _saved_variables(data) == _saved_variables(expected)
    if _QIDI_FILAMENTS.search(name):
        # Uninstall adds the library filaments the Box slots use to QIDI's list (docs/qidi-box.md, The filament
        # library); QIDI's own entries stay as they were.
        import json

        try:
            entries, stock = json.loads(data), json.loads(expected)
        except ValueError:
            return False
        return isinstance(entries, dict) and isinstance(stock, dict) and all(
            entries.get(key) == value for key, value in stock.items())
    return False


def S1_6(checked: Checked) -> list[str]:
    """Back to stock: the printer as it would be had Valve Oil never been installed (the start state's reference),
    and what uninstall keeps (UNINSTALL_KEEPS, VOLATILE, and the files `_same_meaning` compares), whatever any other
    run leaves."""
    if checked.stage != "uninstalled":
        return []
    if checked.uninstall is None or checked.uninstall.outcome != "finished":
        detail = checked.uninstall.detail if checked.uninstall else "not run"
        return [f"uninstall didn't finish: {detail}"]
    reference = checked.baseline.reference
    if reference is None:
        return []
    now = {name: entry for name, entry in index_tree(checked.printer.root).items() if not _kept(name)}
    promised = {name: entry for name, entry in checked.baseline.promised.items() if not _kept(name)}
    problems = []
    for name in sorted(set(now) | set(promised)):
        if now.get(name) == promised.get(name):
            continue
        if name in now and name in promised and now[name][0] == promised[name][0] == "file" and _same_meaning(
                name, checked.printer.root / name, reference / name):
            continue
        state = ("left behind" if name not in promised else "missing" if name not in now
                 else "different" if now[name][0] == promised[name][0] else f"a {now[name][0]}")
        problems.append(f"/{name} is {state} after uninstall")
    return problems


def S1_7(checked: Checked) -> list[str]:
    """Boards. Only for scenarios that flash a board."""
    from installer.runtime import thr_firmware

    if not checked.scenario.flashes_boards or checked.stage != "boot":
        return []
    problems = []
    record = checked.printer.printer_data / thr_firmware.THR_RECOVERY_MARKER
    window = getattr(checked.scenario, "in_flash_window", None)
    if window is not None and window(checked) and not record.exists():
        problems.append("a board was erased and not yet verified, and no flash record is there")
    if record.exists():
        from installer.tests.host.commands import unit_enabled

        unit = checked.host(f"/etc/systemd/system/{thr_firmware.RESCUE_UNIT}")
        if not unit.is_file() or not unit.read_bytes().strip() \
                or not unit_enabled(checked.printer.root, thr_firmware.RESCUE_UNIT):
            problems.append(f"a THR flash record is there without an enabled {thr_firmware.RESCUE_UNIT}")
    return problems


def S1_8(checked: Checked) -> list[str]:
    """Reachable."""
    if checked.stage != "boot":
        return []
    problems = []
    for prefix in REACH:
        names = {name for name in (*checked.baseline.start, *checked.baseline.after_op)
                 if name == prefix or name.startswith(prefix + "/")}
        path = checked.printer.root / prefix
        if path.is_dir() and not path.is_symlink():
            names |= {p.relative_to(checked.printer.root).as_posix() for p in path.rglob("*")}
        elif os.path.lexists(path):
            names.add(prefix)
        for name in sorted(names):
            if not _matches(checked, name):
                problems.append(f"/{name} is neither as before the operation nor as the operation makes it")
    return problems


PROPERTIES: dict[str, Callable[[Checked], list[str]]] = {
    "S1.1": S1_1, "S1.2": S1_2, "S1.3": S1_3, "S1.4": S1_4, "S1.5": S1_5, "S1.6": S1_6, "S1.7": S1_7, "S1.8": S1_8,
}


def sentences() -> dict[str, str]:
    """Each property's id: "<name>: <plain sentence>", from properties.yaml."""
    import yaml

    data = yaml.safe_load(PROPERTIES_FILE.read_text(encoding="utf-8"))
    return {item["id"]: f"{item['name']}: {item['text']}" for item in data["properties"]}


def check(checked: Checked, ids=None) -> list[tuple[str, str]]:
    """Every property's problems at this stage, as (id, problem)."""
    found = []
    for prop, predicate in PROPERTIES.items():
        if ids is not None and prop not in ids:
            continue
        try:
            found += [(prop, text) for text in predicate(checked)]
        except Exception as exc:  # noqa: BLE001 - a check that breaks is a harness problem, shown as one
            found.append(("harness", f"{prop} check failed: {type(exc).__name__}: {exc}\n{traceback.format_exc(limit=5)}"))
    return found
