"""The operator's config changes across the QIDI package a firmware update installs.

QIDI's package removes `config/klipper-macros-qd`, deletes every other regular file in the config folder whose name
isn't one of six it keeps, and installs its stock config. The config backup the update takes before the package runs
holds what was there. After the package installs, and before the saved calibration is restored, this puts back what
the operator changed, judged against QIDI's stock config for the firmware being replaced, which the bundle ships:

- A file QIDI's stock config doesn't have, such as the operator's macros or Shake&Tune's results, comes back as it was.
- In a Klipper or Moonraker config file (`.cfg`, `.conf`), a section the operator added comes back whole, and an option
  they added or changed comes back with their value, over QIDI's new default too. `printer.cfg` is merged on its body
  only. Its SAVE_CONFIG block is the saved calibration's, restored next.
- A value Valve Oil's install sets on this printer, a line it adds, and a section it deletes are never the operator's.
  Neither is an option Klipper's SAVE_CONFIG commented out of the body, nor what QIDI's software rewrites itself. A
  value Valve Oil sets only on another printer is the operator's, such as a Max 4's top speed set by hand to the Q2's.
- What isn't carried is named: a section or option the operator removed from QIDI's stock config, a change to a section
  the new firmware's file doesn't have, an edited QIDI file that isn't Klipper or Moonraker config, a file the new
  firmware no longer has, and everything when the bundle has no stock config for the replaced firmware.

Nothing here fails the update: a file that can't be read or written is named as not carried.
"""
from __future__ import annotations

import re
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath

import yaml

from . import saved_calibration
from .backup import ConfigLink, load_backup_snapshot
from .earlier_names import EARLIER_INCLUDE
from .errors import PathSafetyError
from .fs_atomic import atomic_write_bytes
from .klipper_cfg import AUTOSAVE_HEADER
from .path_safety import ensure_runtime_path_has_no_symlink_components
from .state_file import parse_state_text, snapshot_state

CONFIG = "config"
# The file names QIDI's preinst keeps wherever they are, and the folder it removes whole first.
KEPT_NAMES = frozenset({"timelapse.cfg", "saved_variables.cfg", "MCU_ID.cfg", "fluidd.cfg", "saved_variables.cfg.bak",
                        "motion_accuracy_calibration.json"})
REMOVED_FOLDER = "klipper-macros-qd"
# Valve Oil's own files, which its install writes again, except the results it keeps for the operator.
VALVE_OIL_PREFIXES = ("vo_", "vo-", "tltg_", "tltg-")
VALVE_OIL_RESULTS = ("vo_bed_soak", "vo_shaketune", "vo_phase_correction", "vo_chopper_tuning")
# Files the printer's software writes itself: QIDI's Box code and the boards step write box.cfg, Moonraker its backup,
# Klipper's SAVE_CONFIG its dated backups (which QIDI's app deletes), and earlier releases kept QIDI's originals.
REGENERATED = frozenset({"box.cfg", ".moonraker.conf.bkp"})
KLIPPER_BACKUP = re.compile(r"printer-\d{8}_\d{6}\.cfg$")
EARLIER_ORIGINAL_SUFFIX = ".qidi-orig"
# Options QIDI's software rewrites: its webcam service writes the camera's device path into crowsnest.conf at boot.
REGENERATED_OPTIONS = frozenset({("crowsnest.conf", "device")})
CONFIG_SUFFIXES = (".cfg", ".conf")
SHOWN = 6  # names listed before "and N more"

HEADER = re.compile(r"\[(?P<name>[^\]]+)\]")
INLINE_COMMENT = re.compile(r"\s[#;].*$")


@dataclass
class Carry:
    files: list[str] = field(default_factory=list)  # the operator's own files, written back
    carried: list[str] = field(default_factory=list)  # sections and options put back in QIDI's files
    not_carried: list[str] = field(default_factory=list)  # each with why

    def summary(self, backup: str | None) -> str:
        notes = []
        if self.files:
            notes.append("Put back your files from before the update: " + _listed(self.files) + ".")
        if self.carried:
            notes.append("Kept your config changes: " + _listed(self.carried) + ".")
        if self.not_carried:
            where = f" They're in the config backup {backup}." if backup else ""
            notes.append("Config changes not kept: " + "; ".join(self.not_carried) + "." + where)
        return " ".join(notes)


@dataclass
class ValveOilEdits:
    """What Valve Oil's install changes in QIDI's config files, by file relative to the config folder."""
    values: dict[tuple[str, str, str], set[str]] = field(default_factory=dict)  # (file, section, option) -> values
    deleted: set[tuple[str, str]] = field(default_factory=set)  # (file, section)
    includes: set[tuple[str, str]] = field(default_factory=set)  # (file, section name of an include line)

    def sets(self, file: str, section: str, option: str, value: str) -> bool:
        return value in self.values.get((file, section, option), ())


def valve_oil_edits(manifest, state_text: bytes | None, printer) -> ValveOilEdits:
    """Valve Oil's edits on `printer` from the release's manifest, the variant of each of the printer's firmware keys,
    and the replaced install's ledger. Two printers can share a QIDI version, so variants are matched by the printer's
    firmware keys (`smart5-01.01.02.01`), never by the bare version."""
    edits = ValveOilEdits()
    firmware_keys = set(printer.firmware)

    def value(file: str, section: str, option: str, desired: str) -> None:
        edits.values.setdefault((_relative(file), section, option.lower()), set()).add(_normalized([desired]))

    for patch in manifest.patches.set_options:
        for variant in patch.variants:
            if firmware_keys.intersection(variant.firmwares):
                value(patch.file, patch.section, patch.option, variant.desired)
    for patch in manifest.patches.delete_sections:
        edits.deleted.add((_relative(patch.file), patch.section))
    for spec in manifest.install.ensure_lines:
        match = HEADER.match(spec.line.strip())
        if match:
            edits.includes.add((_relative(spec.file), match.group("name").strip()))
    edits.includes.add(("printer.cfg", EARLIER_INCLUDE.strip()[1:-1]))
    try:
        state = parse_state_text(state_text) if state_text else None
    except (ValueError, yaml.YAMLError):
        state = None
    ledger = state.get("patch_ledger") if isinstance(state, dict) else None
    for entry in ledger if isinstance(ledger, list) else ():
        if not isinstance(entry, dict) or not all(isinstance(entry.get(key), str)
                                                  for key in ("file", "section", "option", "desired")):
            continue
        if entry["option"] == "__section__":
            edits.deleted.add((_relative(entry["file"]), entry["section"]))
        else:
            value(entry["file"], entry["section"], entry["option"], entry["desired"])
    return edits


def carry(*, config_root: Path, printer_data_root: Path, backup_zip: Path, stock_root: Path, manifest, printer,
          firmware: str) -> Carry:
    """Put the operator's changes from the backup back into the config QIDI's package installed for `firmware` on
    `printer`, the manifest's printer being updated."""
    result = Carry()
    snapshot = load_backup_snapshot(backup_zip_path=backup_zip, source_directory=CONFIG)
    replaced = {path[len(CONFIG) + 1:]: data for path, data in snapshot.items()
                if isinstance(data, bytes) and not isinstance(data, ConfigLink)}
    if not stock_root.is_dir():
        result.not_carried.append(f"none of them, since this release has no copy of the replaced firmware's config "
                                  f"to compare them with")
        return result
    edits = valve_oil_edits(manifest, snapshot_state(snapshot), printer)
    for relative in sorted(replaced):
        if not _deleted_by_package(relative) or _not_the_operators(relative):
            continue
        data = replaced[relative]
        stock_path, live = stock_root / relative, config_root / relative
        stock = stock_path.read_bytes() if stock_path.is_file() else None
        if stock == data:
            continue
        config = relative.endswith(CONFIG_SUFFIXES)
        try:
            if stock is None and not live.exists():
                _write(printer_data_root, live, data)
                result.files.append(relative)
            elif not live.is_file():
                result.not_carried.append(f"your changes to {relative} (QIDI firmware {firmware} no longer has it)")
            elif not config:
                why = "your file" if stock is None else "your changes to"
                result.not_carried.append(f"{why} {relative} (QIDI firmware {firmware} installs its own)")
            else:
                text = merge(relative, "" if stock is None else stock.decode("utf-8"), data.decode("utf-8"),
                             live.read_bytes().decode("utf-8"), edits=edits, firmware=firmware, result=result)
                if text is not None:
                    _write(printer_data_root, live, text.encode("utf-8"))
        except (OSError, UnicodeDecodeError, PathSafetyError) as exc:
            result.not_carried.append(f"{relative} ({getattr(exc, 'message', None) or exc})")
    return result


def merge(file: str, stock: str, replaced: str, new: str, *, edits: ValveOilEdits, firmware: str,
          result: Carry) -> str | None:
    """The new firmware's `file` with the operator's changes in `replaced` against `stock`, or None for no change."""
    stock_body, replaced_body, (new_body, new_block) = _body(file, stock), _body(file, replaced), _split(file, new)
    old, operator, current = _parse(stock_body), _parse(replaced_body), _parse(new_body)
    replaced_lines = replaced_body.splitlines()
    saved = set()
    if file == "printer.cfg":
        block = saved_calibration._sections(saved_calibration._block_contents(replaced))
        saved = {(section, option) for section, options in block.items() for option in options}

    # Removals the new firmware's file would undo: reported, unless Valve Oil's install or Klipper's SAVE_CONFIG
    # made them.
    for name, options in old.merged.items():
        if (file, name) in edits.deleted or name not in current.merged:
            continue
        if name not in operator.merged:
            result.not_carried.append(f"{file} [{name}] (you removed it, and QIDI's config has it)")
            continue
        for option in options:
            if (option not in operator.merged[name] and option in current.merged[name]
                    and (name, option) not in saved and (file, option) not in REGENERATED_OPTIONS):
                result.not_carried.append(f"{file} [{name}] {option} (you removed it, and QIDI's config has it)")

    # The operator's sections and options, as edits to the new file.
    replace: dict[int, tuple[int, list[str]]] = {}
    insert: dict[int, list[str]] = {}
    appended: list[list[str]] = []
    for name, options in operator.merged.items():
        if (file, name) in edits.includes:
            continue
        added = name not in old.merged
        if added and name not in current.merged:
            appended.append([line for section in operator.sections if section.name == name
                             for line in replaced_lines[section.header:section.last]])
            result.carried.append(f"{file} [{name}]")
            continue
        changed = [option for option in options
                   if (added or old.merged[name].get(option, (None,))[0] != options[option][0])
                   and not edits.sets(file, name, option, options[option][0])
                   and (file, option) not in REGENERATED_OPTIONS]
        for option in changed:
            label = f"{file} [{name}] {option}"
            if name not in current.merged:
                result.not_carried.append(f"{label} (QIDI firmware {firmware}'s {file} has no [{name}])")
                continue
            lines = replaced_lines[options[option][1].start:options[option][1].end]
            if option in current.merged[name]:
                if current.merged[name][option][0] == options[option][0]:
                    continue
                target = current.merged[name][option][1]
                replace[target.start] = (target.end, lines)
            else:
                last = [section for section in current.sections if section.name == name][-1]
                insert.setdefault(last.last, []).extend(lines)
            result.carried.append(label)
    if not (replace or insert or appended):
        return None

    newline = "\r\n" if "\r\n" in new else "\n"
    lines = new_body.splitlines()
    out: list[str] = []
    index = 0
    while index <= len(lines):
        out.extend(insert.get(index, ()))
        if index == len(lines):
            break
        if index in replace:
            end, replacement = replace[index]
            out.extend(replacement)
            index = end
            continue
        out.append(lines[index])
        index += 1
    if appended:
        while out and not out[-1].strip():
            out.pop()
        out.extend(["", f"# Kept from before QIDI firmware {firmware} was installed"])
        for section in appended:
            out.extend(section)
            out.append("")
    text = newline.join(out).rstrip("\r\n") + newline
    return text + (newline + new_block if new_block else "")


@dataclass
class _Option:
    start: int
    end: int  # after its last value line


@dataclass
class _Section:
    name: str
    header: int
    last: int  # after its header or its last option's last line
    options: list[tuple[str, _Option]]


@dataclass
class _Parsed:
    sections: list[_Section]
    merged: dict[str, dict[str, tuple[str, _Option]]]  # section -> option -> (value, where), later ones winning


def _parse(text: str) -> _Parsed:
    """Sections and options as Klipper's configparser reads them: a repeated section merges, the later value winning;
    option names are lower case; a line indented past its option continues it; whole-line comments and inline comments
    after whitespace don't count."""
    sections: list[_Section] = []
    section = option = None
    indent = 0
    lines = text.splitlines()
    for index, line in enumerate(lines):
        stripped = line.strip()
        if not stripped or stripped[0] in "#;":
            continue
        depth = len(line) - len(line.lstrip())
        if option is not None and depth > indent:
            option.end = section.last = index + 1
            continue
        option = None
        match = HEADER.match(stripped)
        if match:
            section = _Section(match.group("name").strip(), index, index + 1, [])
            sections.append(section)
            continue
        position = min((stripped.find(mark) for mark in ":=" if mark in stripped), default=-1)
        if section is None or position <= 0:
            continue
        option, indent = _Option(index, index + 1), depth
        section.options.append((stripped[:position].strip().lower(), option))
        section.last = index + 1
    merged: dict[str, dict[str, tuple[str, _Option]]] = {}
    for section in sections:
        options = merged.setdefault(section.name, {})
        for name, where in section.options:
            options[name] = (_value(lines[where.start:where.end]), where)
    return _Parsed(sections, merged)


def _value(lines: list[str]) -> str:
    first, *rest = lines
    first = INLINE_COMMENT.sub("", first)
    position = min((first.find(mark) for mark in ":=" if mark in first), default=-1)
    return _normalized([first[position + 1:], *(line for line in rest if line.strip()[:1] not in ("#", ";"))])


def _normalized(lines: list[str]) -> str:
    return "\n".join(part for part in (INLINE_COMMENT.sub("", line).strip() for line in lines) if part)


def _body(file: str, text: str) -> str:
    return _split(file, text)[0]


def _split(file: str, text: str) -> tuple[str, str]:
    """printer.cfg's body and its SAVE_CONFIG block (from its header on); other files are all body."""
    position = text.find(AUTOSAVE_HEADER) if file == "printer.cfg" else -1
    return (text, "") if position < 0 else (text[:position], text[position:])


def _relative(file: str) -> str:
    parts = PurePosixPath(file).parts
    return PurePosixPath(*parts[1:]).as_posix() if parts[:1] == (CONFIG,) else file


def _deleted_by_package(relative: str) -> bool:
    parts = PurePosixPath(relative).parts
    return parts[0] == REMOVED_FOLDER or parts[-1] not in KEPT_NAMES


def _not_the_operators(relative: str) -> bool:
    parts = PurePosixPath(relative).parts
    first, name = parts[0], parts[-1]
    if first.startswith(VALVE_OIL_PREFIXES) and not (first in VALVE_OIL_RESULTS and len(parts) > 1):
        return True
    return (relative in REGENERATED or (len(parts) == 1 and KLIPPER_BACKUP.match(name) is not None)
            or name.endswith(EARLIER_ORIGINAL_SUFFIX))


def _write(printer_data_root: Path, path: Path, data: bytes) -> None:
    ensure_runtime_path_has_no_symlink_components(printer_data_root=printer_data_root, target=path)
    path.parent.mkdir(parents=True, exist_ok=True)
    atomic_write_bytes(path, data)


def _listed(names: list[str]) -> str:
    shown = ", ".join(names[:SHOWN])
    return shown if len(names) <= SHOWN else f"{shown}, and {len(names) - SHOWN} more"
