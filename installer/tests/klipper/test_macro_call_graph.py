from __future__ import annotations

import ast
import re
import tempfile
import unittest
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path

from installer.runtime.klipper_cfg import set_option_value
from installer.runtime.manifest import (
    patch_applies_to_firmware,
    select_patch_variant,
    source_patch_variants_for_firmware,
)
from installer.tests.helpers import REPO_ROOT
from scripts.check_slicer_macros import iter_commands as iter_slicer_commands
from scripts.check_slicer_macros import iter_slicer_files
from scripts.klipper_macro_source import (
    GCODE_MACRO_RE,
    MACRO_ROOT,
    MacroDefinition,
    collect_config_tree_files,
    config_lines,
    extract_gcode_lines,
    installed_macro_files,
    iter_sections,
    iter_static_commands,
    iter_static_macro_calls,
    load_package_manifest,
    manifest_deleted_sections,
    parse_macro_definitions,
    relative,
    strip_gcode_comment,
    unique_paths,
)

MODULE_ROOT = REPO_ROOT / "installer" / "klipper" / "extras"

# QIDI's Klipper ignores unknown commands silently, so every called name must resolve. Each entry is a name the
# printer calls that its installed tree does not define; an entry that no longer matches a finding is an error.
# Entries, like slicer packs, go by the printer's macro folder: the Q2C runs the Q2's macros and packs on the Q2's stock
# macros.
# Prefixes of this project's own names; a call to one is judged even when nothing defines it anywhere.
OWN_NAME_PREFIXES = ("OPTIMIZED_", "_OPTIMIZED_", "TLTG_", "_TLTG_", "VO_", "_VO_")
_M204_REASON = "Klipper's acceleration command, as on every printer."
_SHAPER_CALIBRATE_REASON = "Klipper's input shaper command; the Q2's stock_compat.cfg wraps it in a macro."
_EXTRUSION_AND_FLUSH_REASON = ("QIDI's multi_color_controller f87e3141 registers it, which this printer's newest stock "
                                "PRINT_START calls; the Q2 stock config defines it as a macro.")
_BEEP_REASON = "QIDI's stock _HOME_X and _HOME_Y call it, and no stock config file or Python extra on this printer defines it."
NAME_EXCEPTIONS: dict[str, dict[str, str]] = {
    "max4": {
        "M204": _M204_REASON,
        "SHAPER_CALIBRATE": _SHAPER_CALIBRATE_REASON,
        "EXTRUSION_AND_FLUSH": _EXTRUSION_AND_FLUSH_REASON,
        "resume.saved_extruder_temp": "QIDI's 01.01.06.03 _km_idle_timeout writes it to the stock RESUME, which the "
                                      "Valve Oil's RESUME replaces; Klipper stops that idle G-code there.",
    },
    "plus5": {"M204": _M204_REASON, "SHAPER_CALIBRATE": _SHAPER_CALIBRATE_REASON, "BEEP": _BEEP_REASON,
              "EXTRUSION_AND_FLUSH": _EXTRUSION_AND_FLUSH_REASON},
    "smart5": {"M204": _M204_REASON, "SHAPER_CALIBRATE": _SHAPER_CALIBRATE_REASON, "BEEP": _BEEP_REASON},
    "q2": {
        "M204": _M204_REASON,
        "_KM_IDLE_TIMEOUT": "QIDI's stock idle timeout G-code calls it, and nothing on this printer defines it.",
        "EXTRUSION_AND_FLUSH": ("QIDI's multi_color_controller f87e3141 on 01.01.03.04 registers it, which that "
                                "firmware's stock PRINT_START calls."),
    },
}
# Klipper's own commands on a printer whose stock config leaves them unwrapped. The other printers' stock macros
# wrap them, so the name check judges them; they are never wrapped just to satisfy it.
BUILT_IN_COMMANDS: dict[str, dict[str, str]] = {
    "q2": {
        "CLEAR_PAUSE": "Klipper's pause reset; it leaves QIDI's resume temperature in RESUME_PRINT.",
        "M104": "Klipper's hotend target, without heater scaling.",
        "M140": "Klipper's bed target, without heater scaling.",
        "M190": "Klipper's bed wait, which QIDI's own Q2 macros call.",
        "SAVE_GCODE_STATE": "Klipper's G-code state save, without saved-state tracking.",
        "RESTORE_GCODE_STATE": "Klipper's G-code state restore, without saved-state tracking.",
    },
}


def macro_folder(printer) -> str:
    """The printer's folder under installer/klipper/printers/, which also names its slicer packs."""
    return Path(printer.macros).name


class MacroCallGraphTests(unittest.TestCase):
    def test_name_check_reports_missing_macro_and_variable(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "synthetic.cfg"
            path.write_text(
                "[gcode_macro CALLER]\n"
                "gcode:\n"
                "  {% set g = printer[\"gcode_macro HOLDER\"] %}\n"
                "  MISSING_MACRO\n"
                "  _VO_MISSPELLED\n"
                "  MISSING_WRAPPER{% if g.present %} S1{% endif %}\n"
                "  M117 {g.present} {g.absent} {printer['gcode_macro HOLDER'].gone} {g[\"sub\"]}\n"
                "  M117 {g.optional|default(0)} {g.later}\n"
                "  M117 {g.later|default(0)} {printer['gcode_macro DELETED'].value}\n"
                "  SET_GCODE_VARIABLE MACRO=HOLDER VARIABLE=present VALUE=0\n"
                "  SET_GCODE_VARIABLE MACRO=holder VARIABLE=unset VALUE=0\n"
                "  SET_GCODE_VARIABLE MACRO=NOWHERE VARIABLE=flag VALUE=0\n"
                "  SET_GCODE_VARIABLE MACRO=HOLDER VARIABLE={name} VALUE=0\n"
                "  {% if \"gcode_macro ELSEWHERE\" in printer %}\n"
                "    SET_GCODE_VARIABLE MACRO=ELSEWHERE VARIABLE=flag VALUE=0\n"
                "  {% endif %}\n"
                "[gcode_macro HOLDER]\n"
                "variable_present: 1\n"
                "gcode:\n"
                "[filament_switch_sensor runout]\n"
                "runout_gcode: MISSING_RUNOUT\n",
                encoding="utf-8",
            )
            tree = build_macro_tree((path,))
            known = {"MISSING_MACRO", "MISSING_WRAPPER", "MISSING_RUNOUT", "HOLDER", "DELETED"}
            calls = sorted(call.name for call in unresolved_calls(tree, known))
            fields = sorted(read.field for read in missing_variable_reads(tree, known))
            writes = sorted(write.name for write in missing_variable_writes(tree))
        self.assertEqual(calls, ["MISSING_MACRO", "MISSING_RUNOUT", "MISSING_WRAPPER", "_VO_MISSPELLED"])
        self.assertEqual(fields, ["absent", "gone", "later", "sub", "value"])
        self.assertEqual(writes, ["NOWHERE.flag", "holder.unset"])

    def test_gcode_option_patch_sets_the_called_name(self):
        files, _, texts = stock_and_installed_files("max4", "01.01.07.01")
        printer_cfg = next(path for path in files if path.name == "printer.cfg")
        calls = unresolved_calls(build_macro_tree((printer_cfg,), texts=texts), {"CANCEL_PRINT"})
        self.assertIn("VO_CANCEL_PRINT_ON_ERROR", [call.name for call in calls])

    def test_module_command_resolves_only_with_its_config_installed(self):
        with tempfile.TemporaryDirectory() as tmp:
            caller = Path(tmp) / "caller.cfg"
            caller.write_text("[gcode_macro JOG]\ngcode:\n  VO_BOX_SLOT_JOG SLOT=0 DISTANCE=5\n", encoding="utf-8")
            known = module_commands()
            with_module = build_macro_tree((caller, MACRO_ROOT / "box_slot_jog.cfg"))
            without_module = build_macro_tree((caller,))
            self.assertEqual(unresolved_calls(with_module, known), [])
            self.assertEqual([call.name for call in unresolved_calls(without_module, known)], ["VO_BOX_SLOT_JOG"])

    def test_rename_existing_target_resolves(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "synthetic.cfg"
            path.write_text(
                "[gcode_macro PAUSE]\nrename_existing: BASE_PAUSE  # keep the original\ngcode:\n  BASE_PAUSE\n",
                encoding="utf-8",
            )
            self.assertEqual(unresolved_calls(build_macro_tree((path,)), {"BASE_PAUSE"}), [])

    def test_stale_name_exception_is_an_error(self):
        errors = exception_errors([], {"_CG28": "no longer called"})
        self.assertEqual(len(errors), 1)
        self.assertIn("_CG28", errors[0])

    def test_every_called_name_resolves_on_each_printer(self):
        known = known_names()
        for printer in load_package_manifest().printers:
            with self.subTest(printer=printer.id):
                folder = macro_folder(printer)
                exceptions = {**NAME_EXCEPTIONS.get(folder, {}), **BUILT_IN_COMMANDS.get(folder, {})}
                judged = known | set(exceptions)
                calls: list[UnresolvedName] = []
                reads: list[MissingVariableRead] = []
                for firmware in printer.firmware:
                    tree = installed_tree(printer.id, firmware)
                    slicer_files = iter_slicer_files(REPO_ROOT, folder)
                    calls += unresolved_calls(tree, judged, slicer_files)
                    calls += missing_variable_writes(tree, slicer_files)
                    reads += missing_variable_reads(tree, known)
                errors = exception_errors(calls, exceptions)
                errors += [f"  {relative(read.path)}:{read.line_number}: {read.macro}.{read.field}" for read in reads]
                if errors:
                    self.fail(
                        "Unresolved macro names or variables:\n"
                        + "\n".join(sorted(set(errors)))
                    )

    def test_python_module_calls_resolve_on_each_printer(self):
        # A module's G-code strings are invisible to the config checks above, and Klipper stops at an unknown name.
        known = known_names()
        for printer in load_package_manifest().printers:
            with self.subTest(printer=printer.id):
                exceptions = BUILT_IN_COMMANDS.get(macro_folder(printer), {})
                calls = [
                    call
                    for firmware in printer.firmware
                    for call in unresolved_module_calls(installed_tree(printer.id, firmware), firmware, known)
                    if call.name not in exceptions
                ]
                self.assertEqual(sorted({f"{relative(c.path)}:{c.line_number}: {c.name}" for c in calls}), [])

    def test_python_module_call_fails_when_its_macro_is_missing(self):
        # vo_cold_cut presses the cutter through the common strike macro, so an installed tree without it would stop
        # every cut at the cutter.
        firmware = next(printer for printer in load_package_manifest().printers if printer.id == "q2").firmware[0]
        files, deleted, texts = stock_and_installed_files("q2", firmware)
        motion = (REPO_ROOT / "installer/klipper/macros/cold_cut.cfg").resolve()
        tree = build_macro_tree(files, deleted | {(motion, "gcode_macro _vo_cutter_strike_motion")}, texts)
        calls = unresolved_module_calls(tree, firmware, known_names())
        self.assertEqual({call.name for call in calls} - set(BUILT_IN_COMMANDS["q2"]), {"_VO_CUTTER_STRIKE_MOTION"})

    def test_q2_motors_off_is_valve_oils_alone(self):
        # QIDI's Q2 M84 only disables each stepper again after M84.1 has disabled them all.
        q2 = next(printer for printer in load_package_manifest().printers if printer.id == "q2")
        for firmware in q2.firmware:
            with self.subTest(firmware=firmware):
                files, deleted, texts = stock_and_installed_files("q2", firmware)
                macros, duplicates = parse_macro_definitions(files, excluded_sections=deleted, texts=texts)
                self.assertEqual([pair for pair in duplicates if pair[0].key == "M84"], [])
                self.assertEqual(macros["M84"].path, MACRO_ROOT / "kinematics.cfg")

    def test_commands_registered_in_a_loop_over_literal_names_are_read(self):
        with tempfile.TemporaryDirectory() as tmp:
            module = Path(tmp) / "looped.py"
            module.write_text(
                "TAKEN = ('QIDI_ONE', 'QIDI_TWO')\n"
                "class Module:\n"
                "    def setup(self, handler):\n"
                "        commands = (('LOOP_ONE', handler), ('LOOP_TWO', handler))\n"
                "        for name, command in commands:\n"
                "            self.gcode.register_command(name, command)\n"
                "        for name in TAKEN:\n"
                "            self._take(name, handler)\n"
                "    def _take(self, name, handler):\n"
                "        if self.gcode.register_command(name, None) is None:\n"
                "            return False\n"
                "        self.gcode.register_command(name, handler)\n",
                encoding="utf-8",
            )
            self.assertEqual(registered_commands(module), {"LOOP_ONE", "LOOP_TWO"})
            # Another function's names, or names assigned twice, say nothing about what a loop registers.
            # Nor does a module's name a parameter of the function hides.
            for case, loop in (("elsewhere", "commands"), ("twice", "TWICE"), ("twice in the function", "twice"),
                               ("a parameter", "ONCE")):
                with self.subTest(case):
                    unread = Path(tmp) / f"{case.replace(' ', '_')}.py"
                    unread.write_text(
                        "TWICE = ('TWICE_ONE',)\n"
                        "TWICE = ('TWICE_TWO',)\n"
                        "ONCE = ('ONCE_ONE',)\n"
                        "class Module:\n"
                        "    def other(self):\n"
                        "        commands = ('ELSEWHERE',)\n"
                        "    def setup(self, handler, ONCE=()):\n"
                        "        twice = ('TWICE_ONE',)\n"
                        "        twice = ('TWICE_TWO',)\n"
                        f"        for name in {loop}:\n"
                        "            self.gcode.register_command(name, handler)\n",
                        encoding="utf-8",
                    )
                    with self.assertRaisesRegex(AssertionError, ":11: registered command name is not a literal"):
                        registered_commands(unread)

    def test_module_script_calls_read_joined_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            module = Path(tmp) / "joined.py"
            module.write_text(
                "def run(gcode, extra):\n"
                "    gcode.run_script('\\n'.join(('G90', 'JOINED_ONE')))\n"
                "    gcode.run_script('\\n'.join(filter(None, ['JOINED_TWO', extra])))\n",
                encoding="utf-8",
            )
            names = {name for _, name in module_script_calls(module)}
        self.assertTrue({"G90", "JOINED_ONE", "JOINED_TWO"} <= names, names)

    def test_compatibility_macros_are_absent_from_stock(self):
        # A firmware that ships one of these names needs its own path, not a second definition. Stock sections the
        # installer deletes are the ones the file replaces.
        checked = 0
        for printer in load_package_manifest().printers:
            compat = REPO_ROOT / "installer" / printer.macros / "stock_compat.cfg"
            if not compat.exists():
                continue
            names = {name.lower() for name, _, _ in iter_sections(compat.read_text(encoding="utf-8").splitlines())}
            for firmware in printer.firmware:
                root = REPO_ROOT / "installer" / printer.stock_snapshot(firmware)
                deleted = manifest_deleted_sections(root, firmware)
                for path in collect_config_tree_files(root / "config"):
                    with self.subTest(printer=printer.id, file=relative(path)):
                        stock = {
                            name.lower()
                            for name, _, _ in iter_sections(config_lines(path))
                            if (path.resolve(), name.lower()) not in deleted
                        }
                        self.assertEqual(stock & names, set())
                        checked += 1
        self.assertGreater(checked, 0)


@dataclass(frozen=True)
class MacroTree:
    macros: dict[str, MacroDefinition]
    # Every section that runs G-code, macros included.
    gcode_sections: dict[str, MacroDefinition]
    defined: frozenset[str]
    # Python modules whose config section the tree loads.
    modules: frozenset[Path] = frozenset()


@dataclass(frozen=True)
class UnresolvedName:
    name: str
    path: Path
    line_number: int


@dataclass(frozen=True)
class MissingVariableRead:
    macro: str
    field: str
    path: Path
    line_number: int


MACRO_READ_RE = re.compile(r"""printer\[(["'])gcode_macro (?P<macro>[^"'\]]+)\1\]""")
MACRO_ALIAS_RE = re.compile(
    r"""\{%-?\s*set\s+(?P<alias>\w+)\s*=\s*printer\[(["'])gcode_macro (?P<macro>[^"'\]]+)\2\]\s*-?%\}"""
)
FIELD_RE = re.compile(r"""\.(?P<field>\w+)|\[\s*(["'])(?P<key>\w+)\2\s*\]""")
OPTIONAL_READ_RE = re.compile(r"\s*(?:\|\s*default\(|is\s+(?:not\s+)?defined\b)")


@lru_cache(maxsize=None)
def stock_and_installed_files(printer_id: str, firmware: str):
    """A firmware's stock config plus the printer's Valve Oil macros, the stock sections the installer deletes, and
    the text of each stock file whose G-code options the installer sets."""
    manifest = load_package_manifest()
    printer = next(item for item in manifest.printers if item.id == printer_id)
    root = REPO_ROOT / "installer" / printer.stock_snapshot(firmware)
    files = unique_paths((*collect_config_tree_files(root / "config"), *installed_macro_files(printer_id, firmware)))
    texts: dict[Path, str] = {}
    for patch in manifest.patches.set_options:
        if patch_applies_to_firmware(patch, firmware) and (patch.option == "gcode" or patch.option.endswith("_gcode")):
            path = (root / patch.file).resolve()
            text = texts.get(path) or path.read_text(encoding="utf-8")
            texts[path] = set_option_value(text, patch.section, patch.option, select_patch_variant(patch, firmware).desired)
    return files, manifest_deleted_sections(root, firmware), texts


@lru_cache(maxsize=None)
def installed_tree(printer_id: str, firmware: str) -> MacroTree:
    files, deleted, texts = stock_and_installed_files(printer_id, firmware)
    return build_macro_tree(files, deleted, texts)


@lru_cache(maxsize=None)
def known_names() -> frozenset[str]:
    """Macro names and their rename_existing targets anywhere, deleted stock macros included, and module commands."""
    names = set(module_commands())
    for printer in load_package_manifest().printers:
        for firmware in printer.firmware:
            files, _, texts = stock_and_installed_files(printer.id, firmware)
            names |= macro_names(parse_macro_definitions(files, texts=texts)[0])
    return frozenset(names)


def macro_names(macros: dict[str, MacroDefinition]) -> set[str]:
    """Macro names plus each macro's rename_existing target, which keeps the command it replaces callable."""
    names = set(macros)
    for macro in macros.values():
        names.update(value.upper() for key, value in macro.options if key == "rename_existing")
    return names


@lru_cache(maxsize=None)
def module_sources() -> dict[str, Path]:
    """Each Valve Oil module by the config section that loads it, which is its installed file name."""
    return {
        Path(module.destination).stem: REPO_ROOT / "installer" / module.source
        for module in load_package_manifest().install.extra_modules
    }


def module_commands() -> frozenset[str]:
    return frozenset().union(*(registered_commands(path) for path in MODULE_ROOT.glob("*.py")))


@lru_cache(maxsize=None)
def registered_commands(module: Path) -> frozenset[str]:
    """Commands a module adds. Unregistering a name and registering it once more wraps an existing command."""
    if module.name == "renamed_commands.py":
        # It adds only the earlier names of other commands, and a macro should call the current one.
        return frozenset()
    tree = ast.parse(module.read_text(encoding="utf-8"))
    # A function that registers the name it is given registers each name it is called with.
    # One that unregisters the name and returns when there was no command to take only wraps an existing command,
    # so it adds none.
    wrappers: set[str] = set()
    rewrappers: set[str] = set()
    wrapped: set[int] = set()
    for function in ast.walk(tree):
        if isinstance(function, ast.FunctionDef):
            parameters = {argument.arg for argument in function.args.args}
            for node in ast.walk(function):
                if (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                        and node.func.attr == "register_command" and node.args
                        and isinstance(node.args[0], ast.Name) and node.args[0].id in parameters):
                    wrappers.add(function.name)
                    wrapped.add(id(node))
            if function.name in wrappers and _returns_without_a_command(function, parameters):
                rewrappers.add(function.name)
    calls = sorted(
        (
            node
            for node in ast.walk(tree)
            if isinstance(node, ast.Call)
            and isinstance(node.func, ast.Attribute)
            and node.func.attr in {"register_command", "register_mux_command", *(wrappers - rewrappers)}
            and node.args
            and id(node) not in wrapped
        ),
        key=lambda node: (node.lineno, node.col_offset),
    )
    looped = _loop_names(tree)
    unregistered: set[str] = set()
    names: set[str] = set()
    for call in calls:
        key = ast.dump(call.args[0])
        if len(call.args) > 1 and isinstance(call.args[1], ast.Constant) and call.args[1].value is None:
            unregistered.add(key)
            continue
        if key in unregistered:
            unregistered.remove(key)
            continue
        if isinstance(call.args[0], ast.Name) and (call.args[0].id, id(call)) in looped:
            names.update(name.upper() for name in looped[call.args[0].id, id(call)])
            continue
        if not (isinstance(call.args[0], ast.Constant) and isinstance(call.args[0].value, str)):
            raise AssertionError(f"{relative(module)}:{call.lineno}: registered command name is not a literal")
        names.add(call.args[0].value.upper())
    return frozenset(names)


def _loop_names(tree: ast.Module) -> dict[tuple[str, int], tuple[str, ...]]:
    """(loop variable, id of a call inside the loop) -> the names it takes, for each `for` over a literal tuple, list
    or dict of names, or of tuples starting with one, written in place, in the same function or at module level."""
    module_names = _scope_assignments(tree)
    looped: dict[tuple[str, int], tuple[str, ...]] = {}
    scopes = [tree, *(node for node in ast.walk(tree) if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)))]
    for scope in scopes:
        names = _scope_assignments(scope)
        # A parameter hides the module's name.
        hidden = {arg.arg for arg in ast.walk(scope.args) if isinstance(arg, ast.arg)} if scope is not tree else set()
        for loop in _scope_nodes(scope):
            if not isinstance(loop, ast.For):
                continue
            _read_loop(loop, names, {key: value for key, value in module_names.items() if key not in hidden}, looped)
    return looped


def _scope_nodes(scope: ast.AST):
    """The nodes in SCOPE itself, not in the functions, classes or lambdas it holds."""
    nodes = list(ast.iter_child_nodes(scope))
    while nodes:
        node = nodes.pop()
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Lambda)):
            continue
        yield node
        nodes.extend(ast.iter_child_nodes(node))


def _scope_assignments(scope: ast.AST) -> dict[str, list[ast.expr | None]]:
    """Each name SCOPE assigns, with every value it assigns (None for one that isn't a plain assignment)."""
    assigned: dict[str, list[ast.expr | None]] = {}
    for node in _scope_nodes(scope):
        if isinstance(node, ast.Assign):
            for target in node.targets:
                if isinstance(target, ast.Name):
                    assigned.setdefault(target.id, []).append(node.value)
        elif isinstance(node, (ast.AugAssign, ast.AnnAssign, ast.For)) and isinstance(node.target, ast.Name):
            assigned.setdefault(node.target.id, []).append(None)
    return assigned


def _read_loop(loop: ast.For, names, module_names, looped) -> None:
    source = loop.iter
    if (isinstance(source, ast.Call) and isinstance(source.func, ast.Attribute) and source.func.attr == "items"
            and not source.args):
        source = source.func.value
    if isinstance(source, ast.Name):
        # A name the function assigns is the function's own; only one assigned exactly once has a known value.
        values = names.get(source.id, module_names.get(source.id, []))
        source = values[0] if len(values) == 1 else None
    items = source.keys if isinstance(source, ast.Dict) else getattr(source, "elts", None)
    target = loop.target.elts[0] if isinstance(loop.target, ast.Tuple) else loop.target
    if items is None or not isinstance(target, ast.Name):
        return
    items = [item.elts[0] if isinstance(item, ast.Tuple) and item.elts else item for item in items]
    if not all(isinstance(item, ast.Constant) and isinstance(item.value, str) for item in items):
        return
    for node in ast.walk(loop):
        if isinstance(node, ast.Call):
            looped[target.id, id(node)] = tuple(item.value for item in items)


def _returns_without_a_command(function: ast.FunctionDef, parameters: set[str]) -> bool:
    """Whether FUNCTION takes a parameter's command with `x = ...register_command(name, None)` and returns when x
    is None."""
    taken = {
        target.id
        for node in ast.walk(function)
        if isinstance(node, ast.Assign) and _takes_a_parameters_command(node.value, parameters)
        for target in node.targets if isinstance(target, ast.Name)
    }
    return any(
        isinstance(node, ast.If) and isinstance(node.test, ast.Compare)
        and (isinstance(node.test.left, ast.Name) and node.test.left.id in taken
             or _takes_a_parameters_command(node.test.left, parameters))
        and isinstance(node.test.ops[0], ast.Is) and isinstance(node.test.comparators[0], ast.Constant)
        and node.test.comparators[0].value is None
        and any(isinstance(statement, ast.Return) for statement in node.body)
        for node in ast.walk(function)
    )


def _takes_a_parameters_command(node: ast.expr, parameters: set[str]) -> bool:
    """Whether NODE is `...register_command(name, None)` for a parameter `name`."""
    return (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
            and node.func.attr == "register_command" and len(node.args) == 2
            and isinstance(node.args[0], ast.Name) and node.args[0].id in parameters
            and isinstance(node.args[1], ast.Constant) and node.args[1].value is None)


def build_macro_tree(
    files: tuple[Path, ...], excluded_sections: frozenset[tuple[Path, str]] = frozenset(), texts=None
) -> MacroTree:
    macros, _ = parse_macro_definitions(files, excluded_sections=excluded_sections, texts=texts)
    defined = macro_names(macros)
    modules: set[Path] = set()
    sections = dict(macros)
    for path in files:
        lines = config_lines(path, texts)
        for section_name, header_index, end_index in iter_sections(lines):
            if (path.resolve(), section_name.lower()) in excluded_sections or GCODE_MACRO_RE.match(section_name):
                continue
            module = module_sources().get(section_name.split()[0].lower())
            if module is not None:
                modules.add(module)
                defined |= registered_commands(module)
            gcode_lines = extract_gcode_lines(lines, header_index + 1, end_index)
            if gcode_lines:
                sections[f"{path}:{header_index + 1}"] = MacroDefinition(
                    section_name, path, header_index + 1, gcode_lines
                )
    return MacroTree(macros, sections, frozenset(defined), frozenset(modules))


SCRIPT_RUNNERS = frozenset({"run_script", "run_script_from_command"})


@lru_cache(maxsize=None)
def module_script_calls(module: Path) -> tuple[tuple[int, str], ...]:
    """(line, name) for the first word of each line of the G-code a module sends through run_script, directly, through
    a function that passes its own parameter on, or through a name assigned anywhere in the module. A formatted
    string counts by its literal text; the values formatted into it do not. Not covered: strings held in self.<attr>,
    strings another module builds, and modules that are loaded only through load_object."""
    tree = ast.parse(module.read_text(encoding="utf-8"))
    assigned: dict[str, list[ast.expr]] = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign):
            for target in node.targets:
                if isinstance(target, ast.Name):
                    assigned.setdefault(target.id, []).append(node.value)

    def called(node) -> str | None:
        func = node.func if isinstance(node, ast.Call) else None
        return func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else None

    runners = set(SCRIPT_RUNNERS)
    while True:
        found = {
            function.name
            for function in ast.walk(tree)
            if isinstance(function, ast.FunctionDef) and function.name not in runners
            and any(
                called(node) in runners
                and any(isinstance(arg, ast.Name) and arg.id in {a.arg for a in function.args.args} for arg in node.args)
                for node in ast.walk(function)
            )
        }
        if not found:
            break
        runners |= found

    texts: list[ast.Constant] = []
    seen: set[str] = set()

    def collect(node):
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            texts.append(node)
        elif isinstance(node, ast.JoinedStr) and node.values:
            collect(node.values[0])
        elif isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mod):
            collect(node.left)
        elif isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
            collect(node.left)
            collect(node.right)
        elif isinstance(node, ast.IfExp):
            collect(node.body)
            collect(node.orelse)
        elif isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr == "format":
            collect(node.func.value)
        elif isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr == "join":
            for arg in node.args:
                collect_items(arg)
        elif isinstance(node, ast.Name) and node.id not in seen:
            seen.add(node.id)
            for value in assigned.get(node.id, ()):
                collect(value)

    def collect_items(node):
        # Each joined item starts a line; a call around the items, such as filter(None, ...), passes them on.
        if isinstance(node, (ast.Tuple, ast.List)):
            for item in node.elts:
                collect(item)
        elif isinstance(node, ast.Call):
            for arg in node.args:
                collect_items(arg)
        else:
            collect(node)

    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and called(node) in runners:
            for arg in node.args:
                collect(arg)
    return tuple(sorted({
        (text.lineno, command.upper())
        for text in texts
        for line in text.value.splitlines()
        for command in list(iter_static_commands(line))[:1]
    }))


def unresolved_module_calls(tree: MacroTree, firmware: str, judged) -> list[UnresolvedName]:
    """Judged names that the tree's modules, and the source patches installed on the firmware, send but the tree
    does not define."""
    patches = {
        REPO_ROOT / "installer" / variant.source
        for patch in load_package_manifest().install.source_patches
        for variant in source_patch_variants_for_firmware(patch, firmware)
    }
    judged = JudgedNames(name.upper() for name in judged)
    return [
        UnresolvedName(name, module, line_number)
        for module in sorted(tree.modules | patches)
        for line_number, name in module_script_calls(module)
        if name in judged and name not in tree.defined
    ]


class JudgedNames(frozenset):
    def __contains__(self, name) -> bool:
        return super().__contains__(name) or name.startswith(OWN_NAME_PREFIXES)


def unresolved_calls(tree: MacroTree, judged, slicer_files=()) -> list[UnresolvedName]:
    """Calls to judged names that the tree does not define, from its gcode templates and the given slicer files."""
    judged = JudgedNames(name.upper() for name in judged)
    found = [
        UnresolvedName(call.callee, call.path, call.line_number)
        for call in iter_static_macro_calls(tree.gcode_sections, judged)
        if call.callee not in tree.defined
    ]
    for path in slicer_files:
        for line_number, command, _, _ in iter_slicer_commands(path):
            if command in judged and command not in tree.defined:
                found.append(UnresolvedName(command, path, line_number))
    return found


def missing_variable_reads(tree: MacroTree, known=frozenset()) -> list[MissingVariableRead]:
    """Unguarded reads, direct or through a `{% set x = printer[...] %}` alias, of a field the tree's macro lacks,
    or of any field of a known macro the tree does not define."""
    known = JudgedNames(name.upper() for name in known)
    found: list[MissingVariableRead] = []
    for section in tree.gcode_sections.values():
        lines = [(number, strip_gcode_comment(line)) for number, line in section.gcode_lines]
        aliases = {match["alias"]: match["macro"] for _, line in lines for match in MACRO_ALIAS_RE.finditer(line)}
        alias_re = re.compile(r"(?<![\w.])(" + "|".join(map(re.escape, aliases)) + r")\b") if aliases else None
        for line_number, line in lines:
            targets = [(match["macro"], match.end()) for match in MACRO_READ_RE.finditer(line)]
            if alias_re is not None:
                targets += [(aliases[match[1]], match.end()) for match in alias_re.finditer(line)]
            for macro, end in targets:
                field = FIELD_RE.match(line, end)
                if field is None or line.startswith("(", field.end()) or OPTIONAL_READ_RE.match(line, field.end()):
                    continue
                macro, name = macro.strip(), field["field"] or field["key"]
                target = tree.macros.get(macro.upper())
                if target is None and macro.upper() not in known:
                    continue
                if target is None or f"variable_{name}" not in dict(target.options):
                    found.append(MissingVariableRead(macro, name, section.path, line_number))
    return found


MACRO_WRITE_RE = re.compile(r"\bSET_GCODE_VARIABLE\s+MACRO=(?P<macro>[\w.]+)\s+VARIABLE=(?P<field>\w+)", re.IGNORECASE)
MACRO_PRESENT_RE = re.compile(r"""(["'])gcode_macro (?P<macro>[^"']+)\1\s+in\s+printer\b""")


def missing_variable_writes(tree: MacroTree, slicer_files=()) -> list[UnresolvedName]:
    """SET_GCODE_VARIABLE writes, as `macro.variable`, to a macro or variable the tree lacks, from its gcode
    templates and the given slicer files; Klipper stops the macro or print there with an error. A template that
    checks `"gcode_macro X" in printer` may write to X when the tree lacks it."""
    lines = []
    for section in tree.gcode_sections.values():
        section_lines = [(number, strip_gcode_comment(line)) for number, line in section.gcode_lines]
        guarded = {match["macro"].upper() for _, line in section_lines for match in MACRO_PRESENT_RE.finditer(line)}
        lines += [(section.path, line_number, line, guarded) for line_number, line in section_lines]
    lines += [
        (path, line_number, line.split(";", 1)[0], set())
        for path in slicer_files
        for line_number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1)
    ]
    found: list[UnresolvedName] = []
    for path, line_number, line, guarded in lines:
        for match in MACRO_WRITE_RE.finditer(line):
            target = tree.macros.get(match["macro"].upper())
            # The check anywhere in the section covers every write in it, not only those inside its `if`.
            if target is None and match["macro"].upper() in guarded:
                continue
            if target is None or f"variable_{match['field'].lower()}" not in dict(target.options):
                found.append(UnresolvedName(f"{match['macro']}.{match['field']}", path, line_number))
    return found


def exception_errors(calls: list[UnresolvedName], exceptions: dict[str, str]) -> list[str]:
    names = {call.name for call in calls}
    return [
        *(f"  {relative(call.path)}:{call.line_number}: {call.name}" for call in calls if call.name not in exceptions),
        *(f"  stale exception {name}: {reason}" for name, reason in exceptions.items() if name not in names),
    ]
