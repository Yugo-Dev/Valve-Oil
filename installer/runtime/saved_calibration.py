"""The operator's saved calibration across the QIDI firmware package a firmware update installs.

QIDI's SOC package deletes the config folder except six file names and installs its stock printer.cfg, so Klipper's
SAVE_CONFIG block (bed mesh profiles, input shaper, PID, probe and endstop offsets, whatever SAVE_CONFIG wrote) is
replaced by QIDI's. Its postinst also replaces saved_variables.cfg with the package's defaults when
saved_variables.cfg.bak was missing beforehand. The firmware update captures both before dpkg and puts them back
afterwards, before anything reads the new config:

- A saved section is carried when the new firmware's config still has that section (in printer.cfg, a file it
  includes, or QIDI's own SAVE_CONFIG block), or it is a profile of one that it has (`bed_mesh <name>`,
  `skew_correction <name>`). Every other section is named as not carried.
- A saved option Valve Oil's install sets in printer.cfg is not carried, since its patch needs the option in the file.
- The operator's values win over QIDI's block, option by option.
- The new printer.cfg body is changed only as Klipper's own SAVE_CONFIG would change it: a body option the restored
  block also sets is commented out (on loading, Klipper lets the body win over the block otherwise).
"""
from __future__ import annotations

import ast
import configparser
import glob
import re
from dataclasses import dataclass, field
from pathlib import Path

from .fs_atomic import atomic_write_text
from .klipper_cfg import AUTOSAVE_HEADER

# Klipper's own header (klippy/configfile.py); its SAVE_CONFIG writes the block below it exactly so.
KLIPPER_HEADER = ("\n" + AUTOSAVE_HEADER + "\n#*# DO NOT EDIT THIS BLOCK OR BELOW. The contents are auto-generated.\n"
                  "#*#\n")
PROFILE_SECTIONS = ("bed_mesh", "skew_correction")
# The X/Y chopper registers vo_chopper_tuning saves to the SAVE_CONFIG block, by driver section and option.
CHOPPER_SECTION = re.compile(r"tmc\w+\s+stepper_[xy]$", re.IGNORECASE)
CHOPPER_OPTIONS = frozenset({"driver_tbl", "driver_toff", "driver_hstrt", "driver_hend", "driver_tpfd"})
SECTION_LINE = re.compile(r"^\[(?P<name>[^\]]+)\]")
# Klipper's _strip_duplicates: what a body line's comment and option name are.
COMMENT = re.compile(r"[#;].*$")
OPTION_NAME = re.compile(r"[^A-Za-z0-9_].*$")


@dataclass
class Restore:
    carried: list[str] = field(default_factory=list)  # sections whose saved values were put back
    dropped: list[str] = field(default_factory=list)  # what wasn't, each with why
    saved_variables: str | None = None  # "restored" when QIDI's package had replaced them

    def summary(self) -> str:
        notes = []
        if self.carried:
            notes.append("Restored the saved calibration from before the update: "
                         + ", ".join(f"[{name}]" for name in self.carried) + ".")
        if self.dropped:
            notes.append("Not carried over: " + "; ".join(self.dropped) + ".")
        if self.saved_variables == "restored":
            notes.append("Restored saved_variables.cfg, which QIDI's package had reset to its defaults.")
        return " ".join(notes)


def capture(config_root: Path) -> dict:
    """What has to survive QIDI's package: printer.cfg's SAVE_CONFIG block and saved_variables.cfg, as text."""
    printer = config_root / "printer.cfg"
    variables = config_root / "saved_variables.cfg"
    return {
        "autosave": _block_contents(printer.read_text(encoding="utf-8")) if printer.is_file() else [],
        "saved_variables": variables.read_text(encoding="utf-8") if variables.is_file() else None,
    }


def restore(config_root: Path, captured: dict, *, protected: set[tuple[str, str]], firmware: str) -> Restore:
    """Put the captured calibration back into the config QIDI's package installed."""
    result = Restore()
    old = _sections(captured.get("autosave") or [])
    printer = config_root / "printer.cfg"
    if old:
        text = printer.read_text(encoding="utf-8")
        position = text.find(AUTOSAVE_HEADER)
        body = text if position < 0 else text[:position]
        new = _sections(_block_contents(text))
        available = _config_sections(config_root, body) | set(new)
        merged = {name: dict(options) for name, options in new.items()}
        for name, options in old.items():
            base = name.split(None, 1)[0]
            if name not in available and not (base in PROFILE_SECTIONS and base != name and base in available):
                result.dropped.append(f"[{name}] (QIDI firmware {firmware}'s config has no such section)")
                continue
            if (name, "__section__") in protected:
                result.dropped.append(f"[{name}] (Valve Oil's install sets it)")
                continue
            kept = {option: lines for option, lines in options.items() if (name, option) not in protected}
            result.dropped.extend(f"[{name}] {option} (Valve Oil's install sets it)"
                                  for option in options if option not in kept)
            if kept:
                merged.setdefault(name, {}).update(kept)
                result.carried.append(name)
        if result.carried:
            newline = "\r\n" if "\r\n" in body else "\n"
            block = []
            for name, options in merged.items():
                block.append(f"[{name}]")
                for lines in options.values():
                    block.extend(lines)
                block.append("")
            block.pop()  # Klipper ends the block with its last option, not with an empty `#*#` line
            body = _comment_duplicates(body, merged).rstrip()
            text = newline.join([body, *KLIPPER_HEADER.rstrip().split("\n"),
                                 *(("#*# " + line).strip() for line in block), ""])
            atomic_write_text(printer, text)
    result.saved_variables = _restore_saved_variables(config_root / "saved_variables.cfg",
                                                      captured.get("saved_variables"))
    return result


def without_chopper_registers(text: str) -> str:
    """printer.cfg's text without the X/Y chopper registers in its SAVE_CONFIG block, which uninstall takes out. Without
    vo_chopper_tuning nothing puts the stock registers in place for the sensorless home, so the drivers go back to the
    stock ones they homed on before. The rest of the block stays, and a driver section left empty goes. Text with no
    such registers, or a block Klipper couldn't read, comes back as it is."""
    position = text.find(AUTOSAVE_HEADER)
    if position < 0:
        return text
    try:
        sections = _sections(_block_contents(text))
    except ValueError:
        return text
    kept: dict[str, dict[str, list[str]]] = {}
    changed = False
    for name, options in sections.items():
        if CHOPPER_SECTION.match(name):
            left = {option: lines for option, lines in options.items() if option not in CHOPPER_OPTIONS}
            changed = changed or len(left) != len(options)
            if not left:
                continue
            options = left
        kept[name] = options
    if not changed:
        return text
    body = text[:position]
    newline = "\r\n" if "\r\n" in body else "\n"
    body = body.rstrip()
    if not kept:
        return body + newline
    block = []
    for name, options in kept.items():
        block.append(f"[{name}]")
        for lines in options.values():
            block.extend(lines)
        block.append("")
    block.pop()  # Klipper ends the block with its last option, not with an empty `#*#` line
    return newline.join([body, *KLIPPER_HEADER.rstrip().split("\n"), *(("#*# " + line).strip() for line in block), ""])


def _block_contents(text: str) -> list[str]:
    """The SAVE_CONFIG block's lines without their `#*# ` prefix, as Klipper reads them; [] without a block."""
    position = text.find(AUTOSAVE_HEADER)
    if position < 0:
        return []
    contents = []
    for line in text[position + len(AUTOSAVE_HEADER):].splitlines():
        if not line.strip():
            continue
        if not line.startswith("#*#"):
            raise ValueError("printer.cfg has lines after its SAVE_CONFIG block that Klipper wouldn't read")
        contents.append(line[4:])
    return contents


def _sections(contents: list[str]) -> dict[str, dict[str, list[str]]]:
    """Sections -> option (lower case, as Klipper compares them) -> the option's lines, continuation lines included."""
    sections: dict[str, dict[str, list[str]]] = {}
    options = lines = None
    for content in contents:
        if not content.strip():
            continue
        match = SECTION_LINE.match(content)
        if match:
            options = sections.setdefault(match.group("name").strip(), {})
            lines = None
        elif content[0].isspace():
            if lines is not None:
                lines.append(content)
        elif options is not None:
            lines = options.setdefault(re.split(r"[:=]", content, maxsplit=1)[0].strip().lower(), [])
            lines[:] = [content]
    return sections


def _config_sections(config_root: Path, body: str) -> set[str]:
    """Every section the config defines: printer.cfg's body and the files it includes."""
    names: set[str] = set()
    seen: set[Path] = set()

    def read(text: str, directory: Path) -> None:
        for line in text.splitlines():
            match = SECTION_LINE.match(line.strip())
            if not match:
                continue
            name = match.group("name").strip()
            if not name.startswith("include "):
                names.add(name)
                continue
            for included in sorted(glob.glob(str(directory / name[len("include "):].strip()))):
                path = Path(included).resolve()
                if path in seen or not path.is_file():
                    continue
                seen.add(path)
                included_text = path.read_text(encoding="utf-8", errors="replace")
                position = included_text.find(AUTOSAVE_HEADER)
                read(included_text if position < 0 else included_text[:position], path.parent)

    read(body, config_root)
    return names


def _comment_duplicates(body: str, sections: dict[str, dict[str, list[str]]]) -> str:
    """Klipper's SAVE_CONFIG step: comment out body options the SAVE_CONFIG block sets, with their continuations."""
    lines = body.split("\n")
    section = None
    duplicate = False
    for index, line in enumerate(lines):
        pruned = COMMENT.sub("", line).rstrip()
        if not pruned:
            continue
        if pruned[0].isspace():
            if duplicate:
                lines[index] = "#" + line
            continue
        duplicate = False
        if pruned[0] == "[":
            section = pruned[1:-1].strip()
            continue
        if OPTION_NAME.sub("", pruned).lower() in sections.get(section, {}):
            duplicate = True
            lines[index] = "#" + line
    return "\n".join(lines)


def _variables(text: str) -> dict[str, str]:
    values = {}
    for line in text.splitlines():
        key, separator, value = line.partition("=")
        if separator and not line.lstrip().startswith(("[", "#", ";")):
            values[key.strip()] = value.strip()
    return values


def _restore_saved_variables(path: Path, captured: str | None) -> str | None:
    """Put the operator's saved variables back when QIDI's postinst replaced them with its defaults, keeping any
    variable the package added. Returns "restored", or None when the file kept them."""
    if captured is None:
        return None
    current = path.read_text(encoding="utf-8") if path.is_file() else ""
    old, new = _variables(captured), _variables(current)
    if all(new.get(key) == value for key, value in old.items()):
        return None
    added = [f"{key} = {value}" for key, value in new.items() if key not in old]
    text = captured if captured.endswith("\n") or not captured else captured + "\n"
    atomic_write_text(path, text + "".join(line + "\n" for line in added))
    return "restored"


def repair_saved_variables(path: Path) -> list[str]:
    """Make saved_variables.cfg loadable again after QIDI's postinst, and return the names of the variables repaired.

    The postinst copies each variable missing from saved_variables.cfg out of saved_variables.cfg.bak through
    `echo $value | xargs`, which strips the value's quotes: `last_load_slot = 'slot16'` arrives as
    `last_load_slot = slot16` and `filepath = ''` as `filepath = `. Klipper's save_variables reads the file with
    ConfigParser and then `ast.literal_eval` of every value, and one value it can't read stops Klipper from starting
    ("Unable to parse existing variable file"). Each value that fails that way is written back as a string: an empty
    value as `''`, any other as the repr of its text. Every other line is left as it is, and a file ConfigParser
    itself can't read is left alone."""
    if not path.is_file():
        return []
    text = path.read_text(encoding="utf-8")
    parser = configparser.ConfigParser()  # as QIDI's loader: interpolation and lowercased names included
    try:
        parser.read_string(text)
    except configparser.Error:
        return []
    if not parser.has_section("Variables"):
        return []
    replacements = {}
    for name in parser.options("Variables"):
        try:
            ast.literal_eval(parser.get("Variables", name))
            continue
        except configparser.Error:
            continue  # a "%" ConfigParser can't interpolate: quoting the value doesn't help
        except Exception:  # noqa: BLE001 - QIDI's loader fails on anything literal_eval raises
            pass
        raw = parser.get("Variables", name, raw=True)
        if "\n" in raw:
            continue  # a value continued on further lines; not what the postinst writes
        replacements[name] = repr(raw)
    if not replacements:
        return []
    lines = text.splitlines(keepends=True)
    section = None
    repaired = []
    for index, line in enumerate(lines):
        stripped = line.strip()
        if not stripped or stripped[0] in "#;" or line[0].isspace():
            continue
        if stripped.startswith("["):
            section = stripped[1:stripped.find("]")] if "]" in stripped else None
            continue
        match = re.match(r"([^=:]+?)\s*([=:])", line)
        if section != "Variables" or match is None:
            continue
        name = parser.optionxform(match.group(1).strip())
        if name in replacements and name not in repaired:
            ending = line[len(line.rstrip("\r\n")):]
            lines[index] = f"{match.group(1)} {match.group(2)} {replacements[name]}{ending}"
            repaired.append(name)
    repaired_text = "".join(lines)
    check = configparser.ConfigParser()
    try:
        check.read_string(repaired_text)
        for _, value in check.items("Variables"):
            ast.literal_eval(value)
    except Exception:  # noqa: BLE001 - only a file Klipper loads is written
        return []
    atomic_write_text(path, repaired_text)
    return repaired
