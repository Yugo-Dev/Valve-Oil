"""The crash-point check: cut power at chosen changes of each lifecycle operation, boot, run what comes next, and check
the rank-1 properties (openspec/contracts/safety/properties.yaml).

For each scenario (scenarios.py) the runner:

1. builds the start state once (start_states.py) and runs the operation, its boot, its next run, and an uninstall
   without a cut, in a child, recording every change (recorder.py). That run lists the changes and the commands, is
   the reference the properties compare against, and must itself hold every property;
2. chooses cut points. At PR depth: before the first and the last change made from each distinct installer call
   stack (a flush is a change, so this cuts before the first and last flush from each), and after the last change.
   Deep: before every change, and, for each distinct recovery those cuts led to, again before the first and last
   change from each of its call stacks that no other recovery was cut at (`_recovery_cuts`);
3. runs the operation once in each of `jobs` workers (`_cut_cases`). At each cut no other worker took yet, the worker
   copies out what the power-loss rule leaves (CrashRecorder.cut_copy), puts the copy where the printer's root is, and
   a child boots the result (boot.py), loads Klipper's config, runs the scenario's next run, checks the properties,
   and uninstalls to check S1.6. The operation then carries on to the next cut;
4. runs the operation once with each command the stand-ins carried out made to fail (at PR depth the first and last
   from each call stack), then the same boot, next run, and checks.

A case whose state was judged already is covered by the case that judged it and takes its result: a cut whose copy
has the same digest as an earlier one (every entry's name, kind, mode, and bytes or link text, in the order the copy
wrote them, so their times are in the same order too), a failed command that left the same printer, and an uninstall
from the same printer after the next run (`state_key`, which adds the order of the times in each folder). The root's
own path, which the installer writes into some files, is left out of both, as each case runs under a root of its own.

Children run in parallel, one per core. A failure prints the property, where the cut was, what was lost, what the boot
and next run did, and the command that replays it. A counterexample listed in openspec/contracts/safety/known.yaml
warns instead, and one listed that no longer happens fails. The call sites the runs reached go to
build/safety/reached.json for the unreached scan (unreached.py).

VO_SAFETY_DEBUG=1 keeps the children's stderr and prints what the installer said in each run, and VO_SAFETY_KEEP=1
keeps each case's fake printer, for a replay.

Case ids: `crash/<scenario>/cut-<k>` (before change k; k = N is after the last change),
`crash/<scenario>/fail-<i>` (command i fails), `crash/<scenario>/cut-<k>/recovery-cut-<m>` (deep), and
`crash/<scenario>/uncut`.
"""
from __future__ import annotations

import hashlib
import io
import json
import os
import pickle
import re
import shutil
import signal
import stat
import sys
import tempfile
import time
import traceback
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from installer.tests.host.commands import PARENT_TEMP_ENV, HostCommands, Recorder, _Failed
from installer.tests.safety import boot as boot_module
from installer.tests import helpers
from installer.tests.safety import properties, scenarios as scenario_module, start_states
from installer.tests.safety.recorder import CrashRecorder, _remove_tree
from installer.tests.safety.report import Options, Report

REPO_ROOT = Path(__file__).resolve().parents[3]
KNOWN_FILE = REPO_ROOT / "openspec/contracts/safety/known.yaml"
BUILD = REPO_ROOT / "build/safety"
REACHED_FILE = BUILD / "reached.json"
CUT_EXIT, NOT_REACHED_EXIT, ERROR_EXIT = 77, 78, 79
CASE_SECONDS = 300
FIX_LINE = ("Fix the code so the property holds. Never weaken a property, or add an exception or a known "
            "counterexample, to make it pass (openspec/contracts/safety/README.md).")


# ---- what the runs record -------------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Step:
    """A change or a command, as the report shows it."""

    seq: int
    kind: str
    paths: tuple[str, ...]
    site: str
    stack: tuple[str, ...]
    detail: str = ""

    def describe(self) -> str:
        what = f"{self.kind} {' -> '.join(self.paths)}".strip()
        return f"{what}{' (' + self.detail + ')' if self.detail else ''}"


def _steps(recorder: Recorder) -> list[Step]:
    steps = []
    for event in recorder.events:
        detail = {key: value for key, value in event.detail.items()
                  if key in ("created", "replaced", "exchange", "type", "verb", "units", "offset")}
        if event.command:
            detail["command"] = " ".join(event.command[:4])
        steps.append(Step(event.seq, event.kind, tuple(recorder.printer_path(path) for path in event.paths),
                          event.site, event.stack, ", ".join(f"{k}={v}" for k, v in detail.items())))
    return steps


def _commands(recorder: Recorder) -> list[Step]:
    return [Step(index, "command", (" ".join(ran.argv),), ran.site, ran.stack, "sudo" if ran.sudo else "")
            for index, ran in enumerate(recorder.commands)]


def _reached(*recorders: Recorder) -> set[str]:
    sites: set[str] = set()
    for recorder in recorders:
        for item in (*recorder.events, *recorder.commands):
            sites.update(item.stack)
            if item.site:
                sites.add(item.site)
    return {site.split(" in ")[0] for site in sites}


class FailingCommands(HostCommands):
    """The stand-ins, with the command at `fail_at` (counting every command run, from 0) failing with status 1. A
    command sudo refuses, as for a changed password, fails before it runs, in the uncut run too; at `fail_at` it is
    the failed command as it is."""

    def __init__(self, root: Path, *, fail_at: int, recorder: Recorder | None = None) -> None:
        super().__init__(root, recorder=recorder)
        self.fail_at = fail_at
        self._next = -1
        self.failed: str | None = None

    def __call__(self, command, **kwargs):
        self._next = len(self.recorder.commands)
        try:
            return super().__call__(command, **kwargs)
        finally:
            if self._next == self.fail_at and self.failed is None and len(self.recorder.commands) > self.fail_at:
                ran = self.recorder.commands[self.fail_at]
                if ran.returncode:
                    self.failed = " ".join(ran.argv) + " (refused by sudo)"
            self._next = -1

    def run(self, argv, *, sudo, input=None, binary=False):
        if self._next == self.fail_at:
            self._next = -1
            self.failed = " ".join(argv)
            raise _Failed(f"{argv[0]}: failed (the safety check's injected failure)", 1)
        self._next = -1
        return super().run(argv, sudo=sudo, input=input, binary=binary)


# ---- one case -------------------------------------------------------------------------------------------------------


@dataclass
class Case:
    kind: str  # "uncut", "cut", "fail", "recovery-cut"
    scenario_id: str
    index: int = -1
    second: int = -1

    @property
    def id(self) -> str:
        base = f"crash/{self.scenario_id}"
        if self.kind == "uncut":
            return f"{base}/uncut"
        if self.kind == "cut":
            return f"{base}/cut-{self.index}"
        if self.kind == "fail":
            return f"{base}/fail-{self.index}"
        return f"{base}/cut-{self.index}/recovery-cut-{self.second}"

    @staticmethod
    def parse(case_id: str) -> "Case":
        match = re.fullmatch(r"crash/([^/]+)/(?:(uncut)|cut-(\d+)(?:/recovery-cut-(\d+))?|fail-(\d+))", case_id)
        if not match:
            raise ValueError(f"Not a crash case id: {case_id}")
        scenario, uncut, cut, second, fail = match.groups()
        if uncut:
            return Case("uncut", scenario)
        if fail is not None:
            return Case("fail", scenario, int(fail))
        if second is not None:
            return Case("recovery-cut", scenario, int(cut), int(second))
        return Case("cut", scenario, int(cut))


@dataclass
class Result:
    case: Case
    problems: list[tuple[str, str]] = field(default_factory=list)
    lost: dict[str, list[str]] = field(default_factory=dict)
    log: list[str] = field(default_factory=list)
    next_run: str = ""
    steps: list[Step] = field(default_factory=list)
    commands: list[Step] = field(default_factory=list)
    recovery_steps: list[Step] = field(default_factory=list)
    reached: set[str] = field(default_factory=set)
    timings: dict[str, float] = field(default_factory=dict)
    failed_command: str = ""
    baseline: Any = None
    # The state this case judged (`tree`), or the one an earlier case judged for it (`covered_by`), and how many
    # problems and log lines came before the boot, which a covered case keeps as its own.
    tree: str = ""
    covered_by: str = ""
    split: tuple[int, int] = (0, 0)
    # The printer the uninstall ran from, and what it found, for cases whose uninstall would start from the same one
    # (`uninstall_from`).
    uninstall_key: str = ""
    uninstall_from: str = ""
    uninstall_problems: list[tuple[str, str]] = field(default_factory=list)
    uninstall_reached: set[str] = field(default_factory=set)
    shared: bool = False


class _Context:
    """What every case of a scenario shares, made in the parent before any child forks."""

    def __init__(self, scenario, fix) -> None:
        self.scenario = scenario
        self.fix = fix
        self.template = start_states.template(fix, scenario.start)
        start = start_states.Printer(self.template, fix.printer, fix.firmware, fix.manifest)
        reference = start_states.reference(fix, scenario.start, restored=scenario.operation == "restore",
                                           updated=scenario.operation in scenario_module.STARTS_ON)
        self.baseline = properties.Baseline(start=properties.index_tree(self.template),
                                            start_operator=_start_operator(start), reference=reference,
                                            promised=properties.index_tree(reference))
        self.listed: Result | None = None
        # Where cases claim the states they judge, so a case that reaches one already claimed takes its result
        # (`_claim`, `share`). None for a replay, which judges its case whatever ran before.
        self.shared: Path | None = None
        self.jobs = 1


def _start_operator(printer) -> dict:
    import configparser

    data = properties.operator_data(printer)
    conf = printer.printer_data / "config/moonraker.conf"
    parser = configparser.ConfigParser(strict=False, interpolation=None)
    try:
        parser.read_string(conf.read_text(encoding="utf-8"))
        data["moonraker_sections"] = parser.sections()
    except (OSError, configparser.Error):
        data["moonraker_sections"] = []
    return data


def _fresh_root() -> Path:
    return Path(tempfile.mkdtemp(prefix="vo-crash-")) / "root"


_last_message = ""  # the whole message of the last operation that ended with an error, which may name its recovery


def _run_operation(function, printer, host) -> str:
    """Run an operation; what it ended with."""
    global _last_message
    run = scenario_module.Run(printer, host)
    try:
        function(run)
    except Exception as exc:  # noqa: BLE001 - an installer that stops with an error ended there
        message = getattr(exc, "message", None) or str(exc)
        _last_message = message
        return f"error: {type(exc).__name__}: {message.splitlines()[0][:300] if message else ''}"
    finally:
        if os.environ.get("VO_SAFETY_DEBUG"):
            # What the installer said, for a replay.
            sys.stderr.write(f"---- {function.__name__} said:\n{run.output.getvalue()}\n")
    return "finished"


def _cut_child(context: _Context, case: Case, root: Path, out: Path) -> None:
    """The first child: the operation until the cut, the power-loss rule, and an end with no cleanup."""
    printer = start_states.make_printer(context.fix, context.scenario.start, root)
    listed = context.listed.steps if context.listed else []

    def on_cut(recorder: CrashRecorder) -> None:
        drift = ""
        for index, (got, expected) in enumerate(zip(recorder.events, listed)):
            if got.kind != expected.kind or got.site != expected.site:
                drift = (f"the run took another path than the listed run: change {index} was {got.kind} "
                         f"{' -> '.join(recorder.printer_path(path) for path in got.paths)} at {got.site}, listed "
                         f"as {expected.describe()} at {expected.site}")
                break
        out.write_bytes(pickle.dumps({"lost": recorder.cut_lost, "drift": drift,
                                      "reached": _reached(recorder)}))
        _exit(CUT_EXIT)

    recorder = CrashRecorder(root, cut_at=case.index, on_cut=on_cut)
    host = HostCommands(root, recorder=recorder)
    with recorder:
        _run_operation(context.scenario.run, printer, host)
    recorder.finish()
    _exit(NOT_REACHED_EXIT)


def _fork(function, *args) -> int:
    pid = os.fork()
    if pid == 0:
        code = ERROR_EXIT
        _child()
        try:
            _quiet()
            function(*args)
        except BaseException:  # noqa: BLE001
            traceback.print_exc()
        finally:
            _exit(code)
    _, status = os.waitpid(pid, 0)
    return os.waitstatus_to_exitcode(status)


# In a forked child, from _child: how many of helpers' temporary roots the parent had, and the child's own temporary
# folder.
_CHILD: tuple[int, str] | None = None


def _child() -> None:
    """Start a forked child with a temporary folder of its own, which _exit removes. A child can end at a cut in the
    middle of the installer, so the installer's own temporary files go there rather than beside the parent's."""
    global _CHILD
    # The parent's temporary folder holds what the fixture pinned, such as the release archive the USB drive's
    # hand-off copies, which the stand-ins still take as paths outside the printer (HostCommands.path).
    os.environ.setdefault(PARENT_TEMP_ENV, tempfile.gettempdir())
    folder = tempfile.mkdtemp(prefix="vo-crash-child-")
    tempfile.tempdir = folder
    os.environ["TMPDIR"] = folder
    _CHILD = (len(helpers._TEMP_ROOTS), folder)


def _exit(code: int) -> None:
    """End a forked child without the parent's cleanup, removing the temporary folders it made itself, such as the
    gcode_flow printer that loads Klipper's config and what the installer left in the child's temporary folder."""
    try:
        if _CHILD is not None:
            helpers.remove_temp_roots(_CHILD[0])
            shutil.rmtree(_CHILD[1], ignore_errors=True)
    finally:
        os._exit(code)


def _claim(path: Path, text: str = "") -> bool:
    """Take `path` for this case: True if no other case had, across processes."""
    try:
        descriptor = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    except FileExistsError:
        return False
    try:
        os.write(descriptor, text.encode())
    finally:
        os.close(descriptor)
    return True


def _remove(path: Path) -> None:
    try:
        _remove_tree(os.fspath(path))
    except OSError:
        shutil.rmtree(path, ignore_errors=True)


def state_key(root: Path) -> str:
    """A digest of the printer under `root` as a run finds it: each entry's name, kind, mode, and bytes or link text,
    with the root's own path left out, and in each folder the order of its entries' modification times, which
    Klipper's c_helper.so check and the run logs' order read."""
    own = sorted({os.fsencode(str(root)), os.fsencode(os.path.realpath(root))}, key=len, reverse=True)

    def without_root(data: bytes) -> bytes:
        for prefix in own:
            if prefix in data:
                data = data.replace(prefix, b"\0root\0")
        return data

    digest = hashlib.sha256()
    for directory, dirnames, filenames in os.walk(root):
        dirnames.sort()
        digest.update(b"folder %s\0" % os.fsencode(os.path.relpath(directory, root)))
        times = []
        for name in sorted(dirnames + filenames):
            path = os.path.join(directory, name)
            try:
                info = os.lstat(path)
            except OSError:
                continue
            times.append((info.st_mtime_ns, name))
            digest.update(b"%s\0%o\0" % (os.fsencode(name), info.st_mode))
            if stat.S_ISLNK(info.st_mode):
                digest.update(without_root(os.fsencode(os.readlink(path))) + b"\0")
            elif stat.S_ISREG(info.st_mode):
                try:
                    with open(path, "rb") as handle:
                        digest.update(hashlib.sha256(without_root(handle.read())).digest())
                except OSError:
                    digest.update(b"unreadable\0")
        rank, last = -1, None
        for mtime, name in sorted(times):
            if mtime != last:
                rank, last = rank + 1, mtime
            digest.update(b"%d %s\0" % (rank, os.fsencode(name)))
    return digest.hexdigest()


def _quiet() -> None:
    devnull = os.open(os.devnull, os.O_WRONLY)
    os.dup2(devnull, 1)
    if not os.environ.get("VO_SAFETY_DEBUG"):
        os.dup2(devnull, 2)
    os.close(devnull)


def run_case(context: _Context, case: Case, *, verbose: bool = False) -> Result:
    """One case, in this process (itself a child of the runner); the cut happens in a child of its own."""
    result = Result(case)
    scenario, fix = context.scenario, context.fix
    root = _fresh_root()
    started = time.monotonic()
    try:
        printer = None
        if case.kind in ("cut", "recovery-cut"):
            out = root.parent / "cut.pickle"
            code = _fork(_cut_child, context, case, root, out)
            if code != CUT_EXIT:
                result.problems.append(("harness", f"the operation never reached change {case.index} "
                                                   f"(the child ended with {code})"))
                return result
            cut = pickle.loads(out.read_bytes())
            result.lost, result.reached = cut["lost"], set(cut["reached"])
            if cut["drift"]:
                result.problems.append(("harness", cut["drift"]))
            printer = start_states.Printer(root, fix.printer, fix.firmware, fix.manifest)
        else:
            printer = start_states.make_printer(fix, scenario.start, root)
            recorder = CrashRecorder(root)
            if case.kind == "fail":
                host = FailingCommands(root, fail_at=case.index, recorder=recorder)
            else:
                host = HostCommands(root, recorder=recorder)
            with recorder:
                outcome = _run_operation(scenario.run, printer, host)
            result.log.append(f"{scenario.operation}: {outcome}")
            result.steps, result.commands = _steps(recorder), _commands(recorder)
            result.reached |= _reached(recorder)
            if case.kind == "fail":
                result.failed_command = getattr(host, "failed", None) or ""
                if not result.failed_command:
                    result.problems.append(("harness", f"the operation ran fewer than {case.index + 1} commands"))
                    return result
                if context.shared is not None:
                    # A failure that left the same printer as an earlier one goes on as that one did.
                    key = "state-" + state_key(root)
                    if not _claim(context.shared / key):
                        result.covered_by = key
                        result.timings["operation"] = time.monotonic() - started
                        return result
                    result.tree = key
            elif outcome != "finished":
                result.problems.append(("harness", f"the uncut {scenario.operation} didn't finish: {outcome}"))
            if case.kind == "uncut":
                context.baseline.after_op = properties.index_tree(root)
                context.baseline.partitions = tuple(sorted({
                    step.paths[0].lstrip("/") for step in result.steps if step.kind == "write" and "offset=" in step.detail}))
        result.timings["operation"] = time.monotonic() - started
        _after_the_cut(context, case, printer, result, verbose=verbose)
    except BaseException as exc:  # noqa: BLE001
        if isinstance(exc, KeyboardInterrupt):
            raise
        result.problems.append(("harness", f"{type(exc).__name__}: {exc}\n{traceback.format_exc(limit=8)}"))
    finally:
        result.timings["total"] = time.monotonic() - started
        if not os.environ.get("VO_SAFETY_KEEP"):
            import shutil

            shutil.rmtree(root.parent, ignore_errors=True)
    return result


def _after_the_cut(context: _Context, case: Case, printer, result: Result, *, verbose: bool) -> None:
    """The second child's part: boot, load Klipper, run what comes next, check, and uninstall."""
    scenario = context.scenario
    baseline = context.baseline
    result.split = (len(result.problems), len(result.log))
    started = time.monotonic()
    report = boot_module.boot(printer, scenario, baseline)
    checked = properties.Checked(printer, scenario, baseline, report)
    properties.load_klipper(checked)
    result.timings["boot"] = time.monotonic() - started
    found = properties.check(checked)
    found += [(prop, text) for prop, text in report.problems if prop == "harness"]
    started = time.monotonic()
    second = case.second if case.kind == "recovery-cut" else None
    checked.next_run, recovery_recorder = _next_run(context, printer, result, second=second)
    result.timings["next"] = time.monotonic() - started
    if checked.next_run.outcome == "cut":
        # Deep: the recovery was cut too; boot again and run it once more to the end.
        report = boot_module.boot(printer, scenario, baseline)
        checked.boot = report
        found += [(prop, f"after the recovery's cut: {text}") for prop, text in properties.check(checked, {"S1.1", "S1.2", "S1.3"})]
        checked.next_run, _ = _next_run(context, printer, result, second=None)
    checked.stage = "next"
    if case.kind == "uncut":
        baseline.after_next_operator = properties.operator_data(printer)
    found += [(prop, text) for prop, text in properties.check(checked) if prop in ("S1.4", "S1.5", "harness")]
    started = time.monotonic()
    key = ""
    if context.shared is not None and case.kind != "uncut":
        # The uninstall from a printer an earlier case's next run left too finds what that one found.
        key = "uninstall-" + state_key(printer.root)
    if key and not _claim(context.shared / key):
        result.uninstall_from = key
    else:
        recorder = CrashRecorder(printer.root)
        with recorder:
            outcome = _run_operation(scenario_module.uninstall, printer,
                                     HostCommands(printer.root, recorder=recorder))
        result.uninstall_reached = _reached(recorder)
        result.reached |= result.uninstall_reached
        checked.uninstall = properties.NextRun("finished" if outcome == "finished" else "failed", outcome)
        checked.stage = "uninstalled"
        result.uninstall_problems = properties.check(checked, {"S1.6"})
        result.uninstall_key = key
        found += result.uninstall_problems
    result.timings["uninstall"] = time.monotonic() - started
    result.log += report.log
    result.next_run = _describe_next(checked.next_run)
    result.problems += found
    result.recovery_steps = _steps(recovery_recorder) if recovery_recorder is not None else []
    if case.kind == "uncut":
        result.baseline = baseline


def _describe_next(run: properties.NextRun) -> str:
    text = f"{run.outcome}" + (f": {run.detail}" if run.detail else "")
    if run.recovery:
        text += f"; recovery {run.recovery}"
    return text


def _next_run(context: _Context, printer, result: Result, *, second: int | None):
    scenario = context.scenario
    if second is not None:
        out = printer.root.parent / "recovery-cut.pickle"

        def child():
            def on_cut(recorder):
                out.write_bytes(pickle.dumps({"lost": recorder.cut_lost, "reached": _reached(recorder)}))
                _exit(CUT_EXIT)
            recorder = CrashRecorder(printer.root, cut_at=second, on_cut=on_cut)
            with recorder:
                _run_operation(scenario.next_run, printer, HostCommands(printer.root, recorder=recorder))
            recorder.finish()
            _exit(NOT_REACHED_EXIT)

        code = _fork(child)
        if code == CUT_EXIT:
            cut = pickle.loads(out.read_bytes())
            result.reached |= set(cut["reached"])
            result.log.append(f"recovery cut before its change {second}; lost {_lost_summary(cut['lost'])}")
            return properties.NextRun("cut"), None
        result.problems.append(("harness", f"the recovery never reached change {second}"))
    recorder = CrashRecorder(printer.root)
    with recorder:
        outcome = _run_operation(scenario.next_run, printer, HostCommands(printer.root, recorder=recorder))
    result.reached |= _reached(recorder)
    if outcome == "finished":
        return properties.NextRun("finished"), recorder
    if not _is_refusal(outcome):
        return properties.NextRun("failed", outcome), recorder
    refused = properties.NextRun("refused", outcome)
    # S1.5: the refusal names a documented recovery, and that recovery finishes.
    named = scenario_module.named_recovery(_last_message)
    if named is None:
        refused.recovery = "it names no documented recovery (" + ", ".join(scenario_module.RECOVERIES) + ")"
        return refused, recorder
    recovery = _run_operation(named, printer, HostCommands(printer.root))
    refused.recovery = recovery
    if recovery == "finished":
        again = _run_operation(scenario.next_run, printer, HostCommands(printer.root))
        if again != "finished":
            refused.recovery = f"finished, then the {scenario.next_run.__name__} again: {again}"
    return refused, recorder


def _is_refusal(outcome: str) -> bool:
    """An InstallerError, which says what to do; anything else is a crash."""
    from installer.runtime import errors

    names = {name for name, value in vars(errors).items() if isinstance(value, type) and issubclass(value, Exception)}
    match = re.match(r"error: (\w+):", outcome)
    return bool(match and (match.group(1) in names or match.group(1).endswith("Error")
                           and match.group(1) not in ("OSError", "ValueError", "KeyError", "TypeError",
                                                      "AttributeError", "FileNotFoundError", "IndexError",
                                                      "RuntimeError", "AssertionError", "UnicodeDecodeError")))


def _lost_summary(lost: dict) -> str:
    parts = []
    for key, label in (("empty", "emptied"), ("undone", "undone"), ("reverted", "back to earlier data"),
                       ("partitions", "partitions with old bytes")):
        items = lost.get(key) or []
        if items:
            shown = ", ".join(items[:6]) + (f", and {len(items) - 6} more" if len(items) > 6 else "")
            parts.append(f"{len(items)} {label} ({shown})")
    return "; ".join(parts) or "nothing"


# ---- choosing cuts --------------------------------------------------------------------------------------------------


def pr_cuts(steps: list[Step]) -> list[int]:
    """Before the first and the last change from each distinct call stack, and after the last change."""
    first: dict[tuple, int] = {}
    last: dict[tuple, int] = {}
    for step in steps:
        key = (step.stack or (step.site,), step.kind)
        first.setdefault(key, step.seq)
        last[key] = step.seq
    return sorted(set(first.values()) | set(last.values()) | {len(steps)})


def pr_failures(commands: list[Step]) -> list[int]:
    first: dict[tuple, int] = {}
    last: dict[tuple, int] = {}
    for command in commands:
        key = (command.stack or (command.site,), command.paths[0].split(" ")[0])
        first.setdefault(key, command.seq)
        last[key] = command.seq
    return sorted(set(first.values()) | set(last.values()))


# ---- running cases in parallel --------------------------------------------------------------------------------------


def _parallel(context: _Context, cases: list[Case], jobs: int, progress=None) -> list[Result]:
    folder = Path(tempfile.mkdtemp(prefix="vo-crash-results-"))
    pending = list(enumerate(cases))
    running: dict[int, tuple[int, Case, float]] = {}
    results: dict[int, Result] = {}
    try:
        while pending or running:
            while pending and len(running) < jobs:
                number, case = pending.pop(0)
                out = folder / f"{number}.pickle"
                pid = os.fork()
                if pid == 0:
                    code = 0
                    _child()
                    try:
                        _quiet()
                        signal.signal(signal.SIGALRM, _timed_out)
                        signal.alarm(CASE_SECONDS)
                        result = run_case(context, case)
                        out.write_bytes(pickle.dumps(result))
                    except BaseException:  # noqa: BLE001
                        code = ERROR_EXIT
                    finally:
                        _exit(code)
                running[pid] = (number, case, time.monotonic())
            pid, status = os.waitpid(-1, 0)
            if pid not in running:
                continue
            number, case, _ = running.pop(pid)
            out = folder / f"{number}.pickle"
            if out.exists():
                results[number] = pickle.loads(out.read_bytes())
            else:
                results[number] = Result(case, problems=[("harness", f"the case's process ended with "
                                                                    f"{os.waitstatus_to_exitcode(status)} and no result")])
            if progress:
                progress(len(results), len(cases))
    finally:
        for pid in running:
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass
        import shutil

        shutil.rmtree(folder, ignore_errors=True)
    return [results[number] for number in range(len(cases))]


def _timed_out(signum, frame):
    raise TimeoutError(f"the case took longer than {CASE_SECONDS} s")


# ---- cutting one run of the operation -------------------------------------------------------------------------------


def _case_file(case: Case) -> str:
    return f"{case.index}-{case.second}.pickle"


def _cut_cases(context: _Context, cases: list[Case]) -> list[Result]:
    """The "cut" and "recovery-cut" cases, from one run of the operation in each of `context.jobs` workers rather
    than one run for each cut. Each worker's run takes every cut it reaches that no worker took yet (`_cutting_run`),
    so the workers share them out as they go, and the cuts each judges in a child of its own (`_judge_copy`)."""
    if not cases:
        return []
    wanted: dict[int, list[int | None]] = {}
    for case in cases:
        wanted.setdefault(case.index, []).append(case.second if case.kind == "recovery-cut" else None)
    folder = Path(tempfile.mkdtemp(prefix="vo-crash-cuts-"))
    (folder / "taken").mkdir()
    (folder / "results").mkdir()
    workers: list[int] = []
    try:
        for _ in range(max(1, min(context.jobs, len(wanted)))):
            pid = os.fork()
            if pid == 0:
                code = 0
                _child()
                try:
                    _quiet()
                    _cut_worker(context, wanted, folder)
                except BaseException:  # noqa: BLE001
                    traceback.print_exc()
                    code = ERROR_EXIT
                finally:
                    _exit(code)
            workers.append(pid)
        while workers:
            pid, _ = os.waitpid(-1, 0)
            if pid in workers:
                workers.remove(pid)
        results = []
        for case in cases:
            out = folder / "results" / _case_file(case)
            if out.exists():
                results.append(pickle.loads(out.read_bytes()))
            elif (folder / "taken" / str(case.index)).exists():
                results.append(Result(case, problems=[("harness", f"the worker that took change {case.index} "
                                                                  f"ended without its result")]))
            else:
                results.append(Result(case, problems=[("harness", f"the operation never reached change "
                                                                  f"{case.index}")]))
    finally:
        for pid in workers:
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass
        shutil.rmtree(folder, ignore_errors=True)
    return results


def _cut_worker(context: _Context, wanted: dict, folder: Path) -> None:
    """One worker: a child runs the operation (`_cutting_run`) and stops at each cut it takes with the cut's copy at
    the printer's root; this process judges it in a child (`_judge_copy`) and lets the run go on."""
    base = Path(tempfile.mkdtemp(prefix="vo-crash-"))
    root = base / "root"
    asks_read, asks_write = os.pipe()
    answers_read, answers_write = os.pipe()
    pid = os.fork()
    if pid == 0:
        code = 0
        _child()
        try:
            os.close(asks_read)
            os.close(answers_write)
            _cutting_run(context, wanted, folder, root, asks_write, answers_read)
        except BaseException:  # noqa: BLE001
            traceback.print_exc()
            code = ERROR_EXIT
        finally:
            _exit(code)
    os.close(asks_write)
    os.close(answers_read)
    try:
        with os.fdopen(asks_read, "r", encoding="ascii") as asks:
            for line in asks:
                index, second = (int(part) for part in line.split())
                case = Case("cut" if second < 0 else "recovery-cut", context.scenario.id, index, second)
                _judge_copy(context, case, root, folder / "results" / _case_file(case))
                os.write(answers_write, b"\n")
        os.waitpid(pid, 0)
    finally:
        os.close(answers_write)
        _remove(base)


def _cutting_run(context: _Context, wanted: dict, folder: Path, root: Path, asks: int, answers: int) -> None:
    """The operation, once, with the recorder copying out each cut in `wanted` that this run takes first. A copy whose
    digest an earlier case claimed is covered by that case; any other goes where the printer's root is, with the
    run's own tree set aside, until the worker has judged it."""
    scenario = context.scenario
    printer = start_states.make_printer(context.fix, scenario.start, root)
    listed = context.listed.steps if context.listed else []
    drift = {"checked": 0, "text": ""}

    def check_drift(recorder: CrashRecorder) -> str:
        events = recorder.events
        for index in range(drift["checked"], min(len(events), len(listed))):
            got, expected = events[index], listed[index]
            if not drift["text"] and (got.kind != expected.kind or got.site != expected.site):
                drift["text"] = (f"the run took another path than the listed run: change {index} was {got.kind} "
                                 f"{' -> '.join(recorder.printer_path(path) for path in got.paths)} at {got.site}, "
                                 f"listed as {expected.describe()} at {expected.site}")
        drift["checked"] = max(drift["checked"], min(len(events), len(listed)))
        return drift["text"]

    def on_point(recorder: CrashRecorder, index: int) -> None:
        if not _claim(folder / "taken" / str(index)):
            return
        reached = _reached(recorder)
        text = check_drift(recorder)
        for second in wanted[index]:
            case = Case("cut" if second is None else "recovery-cut", scenario.id, index,
                        -1 if second is None else second)
            out = folder / "results" / _case_file(case)
            try:
                started = time.monotonic()
                copy = root.parent / "cut"
                lost, digest = recorder.cut_copy(os.fspath(copy))
                tree = f"cut-{digest}" + ("" if second is None else f"-recovery-cut-{second}")
                seconds = time.monotonic() - started
                cut = {"lost": lost, "drift": text, "reached": reached, "tree": tree, "seconds": seconds}
                if context.shared is None or _claim(context.shared / tree):
                    (root.parent / "cut.pickle").write_bytes(pickle.dumps(cut))
                    parked = root.parent / "run"
                    os.rename(root, parked)
                    os.rename(copy, root)
                    try:
                        os.write(asks, f"{case.index} {case.second}\n".encode())
                        answered = os.read(answers, 1)
                    finally:
                        _remove(root)
                        os.rename(parked, root)
                    if not answered:
                        raise RuntimeError("the worker stopped")
                else:
                    _remove(copy)
                    result = Result(case, lost=lost, reached=set(reached), covered_by=tree)
                    if text:
                        result.problems.append(("harness", text))
                    result.timings = {"operation": seconds, "total": time.monotonic() - started}
                    out.write_bytes(pickle.dumps(result))
            except Exception:  # noqa: BLE001 - this cut's result says what broke, and the run goes on
                out.write_bytes(pickle.dumps(Result(case, problems=[("harness", traceback.format_exc(limit=8))])))

    recorder = CrashRecorder(root, points=wanted, on_point=on_point)
    host = HostCommands(root, recorder=recorder)
    with recorder:
        _run_operation(scenario.run, printer, host)
    recorder.finish()


def _judge_copy(context: _Context, case: Case, root: Path, out: Path) -> None:
    """Boot, run next, check, and uninstall the cut at `root`, in a child, as run_case does after its cut."""
    cut = pickle.loads((root.parent / "cut.pickle").read_bytes())

    def judge() -> None:
        signal.signal(signal.SIGALRM, _timed_out)
        signal.alarm(CASE_SECONDS)
        started = time.monotonic()
        result = Result(case, lost=cut["lost"], reached=set(cut["reached"]), tree=cut["tree"])
        result.timings["operation"] = cut["seconds"]
        if cut["drift"]:
            result.problems.append(("harness", cut["drift"]))
        try:
            fix = context.fix
            _after_the_cut(context, case, start_states.Printer(root, fix.printer, fix.firmware, fix.manifest), result,
                           verbose=False)
        except BaseException as exc:  # noqa: BLE001
            if isinstance(exc, KeyboardInterrupt):
                raise
            result.problems.append(("harness", f"{type(exc).__name__}: {exc}\n{traceback.format_exc(limit=8)}"))
        result.timings["total"] = time.monotonic() - started + cut["seconds"]
        out.write_bytes(pickle.dumps(result))

    code = _fork(judge)
    if not out.exists():
        out.write_bytes(pickle.dumps(Result(case, lost=cut["lost"], problems=[
            ("harness", f"the case's process ended with {code} and no result")])))


def share(results: list[Result]) -> None:
    """Give each case covered by another's state (`Result.covered_by`, `Result.uninstall_from`) that case's result.
    Run again as more results come in: a case is given its result once."""
    uninstalls = {result.uninstall_key: result for result in results if result.uninstall_key}
    for result in results:
        if not result.uninstall_from:
            continue
        first = uninstalls.get(result.uninstall_from)
        if first is None:
            continue
        result.problems += first.uninstall_problems
        result.reached |= first.uninstall_reached
        result.uninstall_problems, result.uninstall_reached = first.uninstall_problems, first.uninstall_reached
        result.uninstall_from = ""
    trees = {result.tree: result for result in results if result.tree}
    for result in results:
        if not result.covered_by or result.shared:
            continue
        first = trees.get(result.covered_by)
        if first is None or first.uninstall_from:
            continue
        result.split = (len(result.problems), len(result.log))
        result.problems += first.problems[first.split[0]:]
        result.log += first.log[first.split[1]:]
        result.next_run, result.recovery_steps = first.next_run, first.recovery_steps
        result.reached |= first.reached
        result.shared = True


def _unshared(results: list[Result]) -> None:
    """A case left covered by a state whose case gave no result."""
    for result in results:
        if (result.covered_by and not result.shared) or result.uninstall_from:
            result.problems.append(("harness", f"covered by the case that judged state "
                                               f"{result.covered_by or result.uninstall_from}, which left no result"))


# ---- the check ------------------------------------------------------------------------------------------------------


def load_known() -> list[dict]:
    import yaml

    data = yaml.safe_load(KNOWN_FILE.read_text(encoding="utf-8")) or {}
    return list(data.get("known") or [])


def _prepare(scenario, fixtures: dict) -> _Context:
    key = (scenario.printer, scenario.firmware_version)
    if key not in fixtures:
        fixtures[key] = start_states.fixture(scenario.printer, scenario.firmware_version)
        fixtures[key].active().__enter__()  # held for the whole check; children inherit it
    return _Context(scenario, fixtures[key])


def _warm(context: _Context, listed: Result) -> None:
    """Import and compile in the parent what every child would, so children start warm: Klipper's modules and the
    macros' templates, loaded from an installed printer."""
    import shutil

    root = _fresh_root()
    try:
        printer = start_states.make_printer(context.fix, context.scenario.start, root)
        host = HostCommands(root)
        pid = os.fork()
        if pid == 0:
            try:
                _child()
                _quiet()
                _run_operation(context.scenario.run, printer, host)
            finally:
                _exit(0)
        os.waitpid(pid, 0)
        from installer.tests.gcode_flow import printer as flow, qidi

        try:
            flow.FlowPrinter(printer.printer, box=qidi.BoxSetup(), printer_data=printer.printer_data,
                             klipper_root=printer.root / start_states.KLIPPER, firmware=printer.firmware)
        except BaseException:  # noqa: BLE001 - only warming
            pass
        finally:
            flow.close_printers()
    finally:
        shutil.rmtree(root.parent, ignore_errors=True)


def run(options: Options = Options(), *, out=sys.stdout, scenario_ids: list[str] | None = None) -> Report:
    sys.dont_write_bytecode = True
    deep, printer = options.deep, options.printer
    jobs = options.jobs or os.cpu_count() or 4
    import shutil
    report = Report()
    sentences = properties.sentences()
    known = load_known()
    fixtures: dict = {}
    chosen = [scenario for scenario in scenario_module.scenarios()
              if (not printer or scenario.printer == printer) and (not scenario_ids or scenario.id in scenario_ids)]
    for scenario in chosen:
        report.scenarios.append(scenario.id)
        started = time.monotonic()
        context = _prepare(scenario, fixtures)
        listed = _parallel(context, [Case("uncut", scenario.id)], 1)[0]
        context.listed = listed
        if listed.baseline is not None:
            context.baseline = listed.baseline
        report.reached |= listed.reached
        if any(prop == "harness" for prop, _ in listed.problems) or listed.baseline is None:
            _record_results(report, context, [listed], sentences, known)
            report.failures.append(f"{scenario.id}: the uncut run failed, so no cut was run")
            continue
        _warm(context, listed)
        steps, commands = listed.steps, listed.commands
        cuts = list(range(len(steps) + 1)) if deep else pr_cuts(steps)
        failures = list(range(len(commands))) if deep else pr_failures(commands)
        if options.shard:
            cuts, failures = _share(cuts, options.shard), _share(failures, options.shard)
        listing = time.monotonic() - started
        out.write(f"{scenario.id}: {len(steps)} changes and {len(commands)} commands; {len(cuts)} cuts and "
                  f"{len(failures)} command failures {'(deep)' if deep else 'at PR depth'}"
                  f"{', shard %d/%d' % options.shard if options.shard else ''} on {jobs} cores\n")
        out.flush()
        started = time.monotonic()
        context.jobs = jobs
        context.shared = Path(tempfile.mkdtemp(prefix="vo-crash-states-"))
        try:
            results = _cut_cases(context, [Case("cut", scenario.id, k) for k in cuts])
            results += _parallel(context, [Case("fail", scenario.id, i) for i in failures], jobs)
            share(results)
            if deep:
                results += _recovery_cuts(context, results, jobs, out)
                share(results)
            _unshared(results)
        finally:
            shutil.rmtree(context.shared, ignore_errors=True)
            context.shared = None
        elapsed = time.monotonic() - started
        for result in results:
            report.reached |= result.reached
        _record_results(report, context, [listed, *results], sentences, known,
                        stale=lambda entry: not options.shard)
        judged = [result for result in results if not result.covered_by]
        per_case = sum(result.timings.get("total", 0.0) for result in judged) / max(1, len(judged))
        parts = {name: sum(result.timings.get(name, 0.0) for result in judged) / max(1, len(judged))
                 for name in ("operation", "boot", "next", "uninstall")}
        uninstalled = sum(1 for result in judged if result.uninstall_key)
        report.lines.append(
            f"{scenario.id}: N={len(steps)} changes, {len(commands)} commands; {len(results)} cases "
            f"({len(cuts)} cuts, {len(failures)} command failures) in {elapsed:.0f} s on {jobs} cores after "
            f"{listing:.1f} s listing; {len(judged)} distinct states judged and {len(results) - len(judged)} cases "
            f"covered by one, {uninstalled} uninstalls run; {per_case:.2f} s per state judged (copying the cut "
            f"{parts['operation']:.2f}, boot and Klipper load {parts['boot']:.2f}, next run {parts['next']:.2f}, "
            f"uninstall {parts['uninstall']:.2f})")
    _write_reached(report)
    return report


def _share(indices: list[int], shard: tuple[int, int]) -> list[int]:
    """The K-th of N even runs of the cuts or failures. Neighbouring cuts leave the same tree most often, so a run of
    them keeps more of the cuts one judged state covers than taking every N-th would."""
    index, count = shard
    return indices[len(indices) * (index - 1) // count:len(indices) * index // count]


def _recovery_cuts(context: _Context, results: list[Result], jobs: int, out) -> list[Result]:
    """Deep: cut the recoveries the first cuts led to. Each distinct recovery is cut at PR depth, before the first and
    last change from each of its call stacks, and a change from a call stack an earlier recovery was already cut at is
    skipped: the recoveries are the same next install from different states, and cutting each at every stack took
    hours for one scenario."""
    seen: dict[tuple, Case] = {}
    steps_of: dict[tuple, list[Step]] = {}
    for result in results:
        if result.case.kind != "cut" or not result.recovery_steps:
            continue
        signature = tuple((step.kind, step.stack or (step.site,)) for step in result.recovery_steps)
        if signature not in seen:
            seen[signature] = result.case
            steps_of[signature] = result.recovery_steps
    cut_keys: set[tuple] = set()
    cases = []
    for signature, case in seen.items():
        steps = steps_of[signature]
        for second in pr_cuts(steps)[:-1]:
            key = (steps[second].kind, steps[second].stack or (steps[second].site,))
            if key in cut_keys:
                continue
            cut_keys.add(key)
            cases.append(Case("recovery-cut", case.scenario_id, case.index, second))
    out.write(f"{context.scenario.id}: {len(seen)} distinct recoveries, {len(cases)} recovery cuts\n")
    return _cut_cases(context, cases)


def _write_reached(report: Report) -> None:
    BUILD.mkdir(parents=True, exist_ok=True)
    REACHED_FILE.write_text(json.dumps({"scenarios": sorted(report.scenarios), "sites": sorted(report.reached)},
                                       indent=0) + "\n", encoding="utf-8")


def _record_results(report: Report, context: _Context, results: list[Result], sentences, known, *,
                    stale=lambda entry: False) -> None:
    """Group the failures, and warn on those known.yaml lists. `stale(entry)` says whether these results are every case
    an entry's counterexample could show in, so an entry none of them matched no longer happens."""
    scenario = context.scenario
    known_here = [entry for entry in known if str(entry.get("id", "")).startswith(f"crash/{scenario.id}/")]
    matched: dict[int, list[str]] = {}
    groups: dict[tuple, list[tuple[Result, list[str]]]] = {}
    for result in results:
        by_property: dict[str, list[str]] = {}
        for prop, text in result.problems:
            by_property.setdefault(prop, []).append(text)
        for prop, texts in by_property.items():
            unknown = []
            for text in texts:
                entry = next((index for index, entry in enumerate(known_here) if entry.get("property") == prop
                              and entry.get("found") and re.search(entry["found"], text.splitlines()[0])), None)
                if entry is None:
                    unknown.append(text)
                else:
                    matched.setdefault(entry, []).append(result.case.id)
            if unknown:
                groups.setdefault((prop, _normalise(unknown[0])), []).append((result, unknown))
    for index, entry in enumerate(known_here):
        cases = sorted(set(matched.get(index, ())), key=lambda case_id: [int(n) for n in re.findall(r"\d+", case_id)])
        if cases:
            shown = ", ".join(cases[:5]) + (f", and {len(cases) - 5} more" if len(cases) > 5 else "")
            report.warnings.append(f"known counterexample {entry.get('id')} ({entry.get('property')}, issue "
                                   f"{entry.get('issue')}): {entry.get('summary', '').strip()} Seen at {shown}.")
        elif stale(entry):
            report.failures.append(
                f"{entry.get('id')}: listed in openspec/contracts/safety/known.yaml for {entry.get('property')} "
                f"({entry.get('found')!r}), which no longer happens. Remove its entry with the fix.")
    for (prop, _), members in groups.items():
        result, texts = members[0]
        report.failures.append(format_failure(context, result, prop, texts, sentences,
                                              others=[member.case.id for member, _ in members[1:]]))


def _normalise(text: str) -> str:
    # Temporary names (fs_atomic's, the guarded patches' uuids) and numbers differ from cut to cut.
    return re.sub(r"\.vo-[0-9a-f]{32}\.tmp|\.[a-z0-9_]{8}\b|\d+", "#", text.splitlines()[0])[:200]


def format_failure(context: _Context, result: Result, prop: str, texts: list[str], sentences,
                   others: list[str] = ()) -> str:
    scenario = context.scenario
    listed = context.listed
    sentence = sentences.get(prop, "Harness: the check itself must run" if prop == "harness" else prop)
    lines = [f"{prop} {sentence}",
             f"  operation: {scenario.operation}; printer: {scenario.printer}; firmware: "
             f"{scenario.firmware_version}; start state: {scenario.start}"]
    case = result.case
    steps = listed.steps if listed else []
    if case.kind in ("cut", "recovery-cut"):
        if case.index < len(steps):
            step = steps[case.index]
            lines.append(f"  cut point: change {case.index} of {len(steps)}, before {step.describe()}")
            lines += [f"    at {frame}" for frame in (step.stack[:4] or (step.site,))]
        else:
            lines.append(f"  cut point: change {case.index} of {len(steps)}, after the last change")
        if case.kind == "recovery-cut":
            lines.append(f"  and the recovery cut before its change {case.second}")
        lines.append(f"  lost: {_lost_summary(result.lost)}")
    elif case.kind == "fail":
        command = listed.commands[case.index] if listed and case.index < len(listed.commands) else None
        lines.append(f"  failed command: {case.index} of {len(listed.commands) if listed else '?'}, "
                     f"{result.failed_command or (command.paths[0] if command else '?')}")
        if command:
            lines += [f"    at {frame}" for frame in (command.stack[:4] or (command.site,))]
    else:
        lines.append("  cut point: none (the run without a cut)")
    boot_lines = [line for line in result.log if not line.startswith(("S1.", "harness"))]
    lines.append("  boot: " + ("; ".join(boot_lines[:12]) or "nothing ran"))
    lines.append(f"  next run: {result.next_run or 'not reached'}")
    for text in texts[:8]:
        first, *rest = text.splitlines()
        lines.append(f"  found: {first}")
        lines += [f"    {line}" for line in rest[:12]]
    if len(texts) > 8:
        lines.append(f"  found: and {len(texts) - 8} more")
    lines.append(f"  replay: python3 scripts/check_safety.py --replay {case.id}")
    if others:
        shown = ", ".join(others[:15]) + (f", and {len(others) - 15} more" if len(others) > 15 else "")
        lines.append(f"  same at: {shown}")
    lines.append(f"  {FIX_LINE}")
    return "\n".join(lines)


def replay(case_id: str, *, out=sys.stdout) -> Report:
    """Run one case alone, and show it in full."""
    sys.dont_write_bytecode = True
    case = Case.parse(case_id)
    scenario = scenario_module.by_id(case.scenario_id)
    context = _prepare(scenario, {})
    listed = _parallel(context, [Case("uncut", scenario.id)], 1)[0]
    context.listed = listed
    if listed.baseline is not None:
        context.baseline = listed.baseline
    report = Report(scenarios=[scenario.id])
    if case.kind == "uncut":
        result = listed
    else:
        result = _parallel(context, [case], 1)[0]
    steps = listed.steps
    if case.kind in ("cut", "recovery-cut"):
        out.write(f"{case.id}: the changes around the cut\n")
        for step in steps[max(0, case.index - 4):case.index + 2]:
            marker = ">>" if step.seq == case.index else "  "
            out.write(f"{marker} {step.seq}: {step.describe()} at {step.site}\n")
        out.write(f"lost: {_lost_summary(result.lost)}\n")
    out.write("boot and next run:\n" + "".join(f"  {line}\n" for line in result.log))
    out.write(f"next run: {result.next_run}\n")
    _record_results(report, context, [result], properties.sentences(), load_known(),
                    stale=lambda entry: entry.get("id") == case_id)
    if not result.problems:
        report.lines.append(f"{case.id}: every property holds")
    return report
