#!/usr/bin/env python3
"""Build vo-services, Valve Oil's services' program, and vo_klippy.so, Valve Oil's Klipper library, for the printers
and check them against the committed builds.

The printers run `installer/system/vo_services/vo-services`, a static aarch64-unknown-linux-musl program built from
`rust/`, which also builds in four files from elsewhere in the checkout, `scripts/fonts/Montserrat-VF.ttf`,
`scripts/fonts/NotoSansSC-VF.ttf`, `ui/public/favicon.svg`, and `ui/public/valve-tag-mark.svg`, for the VO screen. This script builds it in Rust's
Alpine image for arm64, pinned by digest, whose toolchain is the one `rust/rust-toolchain.toml` names and whose native
target is the printers'. The image's gcc and musl build C
dependencies for the same target, and the script adds cmake and make at pinned versions for those built with CMake,
such as libjpeg-turbo, in a local image named for its recipe. The build is `--locked`, in a fresh target directory,
with fixed paths inside the container, so the same source gives the same bytes. With `--install` it copies the build
over the committed one; without, it fails when the two differ.

The same container builds `rust/crates/vo-klippy` as `installer/system/klipper_tree/vo_klippy.so`, which the installer
puts in Valve Oil's Klipper tree beside c_helper.so (installer/runtime/klipper_tree.py) and Klipper's Python, a glibc
program, loads with cffi. It builds in a target directory of its own with `-C target-feature=-crt-static`, since a
musl target makes no shared library while linking statically, and that flag reaches no other build. The crate uses no
C library of its own, so the library needs none. The build fails unless it names no shared library it needs, exports
only `vo_bulk_` and `vo_sweep_` functions, and leaves to the process that loads it only the symbols in
LIBRARY_UNDEFINED, which glibc provides or which are weak and may stay unset. Without `--install` it also fails when VO_KLIPPY_SHA256 in
installer/runtime/klipper_tree.py isn't the build's.

Docker runs the arm64 image natively on an Apple silicon Mac or an arm64 Linux runner, and through emulation
elsewhere. Crate downloads are kept in ~/.cache/valve-oil/cargo (`VO_CACHE_DIR` moves it).

Since the same source gives the same bytes, each build's digest is kept in ~/.cache/valve-oil/vo-services-builds/
under a hash of what it was built from: rust/'s files, the two files from outside it, and this script. A check of
source already built here compares with those digests without building again; `--rebuild` builds anyway. CI keeps
the digests its own runs built (.github/workflows/check-changed.yml), so it builds only source it hasn't built.
"""
from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from installer.runtime import klipper_tree  # noqa: E402
from scripts.vo_cache import cache_dir  # noqa: E402

WORKSPACE = REPO_ROOT / "rust"
PROGRAM = REPO_ROOT / "installer/system/vo_services/vo-services"
LIBRARY = klipper_tree.VO_KLIPPY_PAYLOAD
LIBRARY_PACKAGE = "vo-klippy"
# The library's functions Klipper calls through cffi, and the only symbols it may export.
LIBRARY_EXPORT_PREFIXES = ("vo_bulk_", "vo_sweep_")
# What the library may leave to the process that loads it: the memory functions LLVM calls for copies, fills and
# comparisons, and getauxval, which compiler-builtins' atomics read the CPU's features with, all of them glibc's in
# Klipper's Python; and the weak hooks in gcc's crtbeginS.o, which stay unset where nothing provides them.
LIBRARY_UNDEFINED = frozenset({
    "memcpy", "memmove", "memset", "memcmp", "bcmp", "getauxval",
    "__cxa_finalize", "_ITM_registerTMCloneTable", "_ITM_deregisterTMCloneTable",
    "__register_frame_info", "__deregister_frame_info",
})
TARGET = "aarch64-unknown-linux-musl"
# rust:1.97.1-alpine for linux/arm64 (Alpine 3.24), whose rustc runs as aarch64-unknown-linux-musl.
BUILD_IMAGE = "rust:1.97.1-alpine@sha256:58cc31b637500a7e9098d1592f698a79de86c4b8ffa523195e069399ed06cda3"
TOOLCHAIN = "1.97.1"
# What C dependencies build with, besides the image's gcc 15.2.0, binutils 2.45.1, and musl 1.2.6: Alpine 3.24's
# packages at these versions. Alpine keeps one version of each in a release's repository, so a newer one there fails
# this build until it is pinned here; it never changes a build silently.
BUILD_PACKAGES = ("cmake=4.2.3-r0", "make=4.4.1-r4")
# What the VO screen builds in from outside rust/.
OUTSIDE_SOURCES = (
    "scripts/fonts/Montserrat-VF.ttf",
    "scripts/fonts/NotoSansSC-VF.ttf",
    "scripts/fonts/MPLUS1-VF.ttf",
    "ui/public/favicon.svg",
    "ui/public/valve-tag-mark.svg",
)
DOCKERFILE = f"""FROM {BUILD_IMAGE}
RUN apk add --no-cache {' '.join(BUILD_PACKAGES)}
"""

BUILD_SCRIPT = r"""
set -eu
cd /repo/rust
cargo build --release --locked --target "$TARGET" -p "$PACKAGE"
cp "$CARGO_TARGET_DIR/$TARGET/release/$PACKAGE" "/out/$PACKAGE"
# The Klipper library: dynamically linked, in a target directory of its own, so its flags reach nothing above.
# RUSTFLAGS takes the place of the target's flags for this build only.
CARGO_TARGET_DIR=/tmp/library-target RUSTFLAGS="$LIBRARY_RUSTFLAGS" \
    cargo build --release --locked --target "$TARGET" -p "$LIBRARY_PACKAGE"
cp "/tmp/library-target/$TARGET/release/libvo_klippy.so" /out/vo_klippy.so
readelf -d /out/vo_klippy.so > /out/vo_klippy.dynamic
readelf --dyn-syms -W /out/vo_klippy.so > /out/vo_klippy.dyn-syms
"""


def source_key(repo: Path = REPO_ROOT) -> str:
    """A hash of every file the build reads: rust/'s files git doesn't ignore, those from outside it, and this
    script, which names the image and how it builds."""
    listed = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "rust"],
                            cwd=repo, check=True, capture_output=True).stdout.decode().split("\0")
    names = sorted({*filter(None, listed), *OUTSIDE_SOURCES, str(Path(__file__).resolve().relative_to(repo))})
    digest = hashlib.sha256()
    for name in names:
        path = repo / name
        if not path.is_file():  # deleted in the working tree
            continue
        digest.update(name.encode() + b"\0" + hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def pinned_toolchain() -> str:
    match = re.search(r'^channel = "([^"]+)"', (WORKSPACE / "rust-toolchain.toml").read_text(), re.MULTILINE)
    return match.group(1) if match else ""


def build_image() -> str:
    """The local build image, named for its recipe, built when it isn't there yet."""
    tag = f"valve-oil/vo-services-build:{hashlib.sha256(DOCKERFILE.encode()).hexdigest()[:16]}"
    present = subprocess.run(["docker", "image", "inspect", tag], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if present.returncode != 0:
        subprocess.run(["docker", "build", "--platform", "linux/arm64", "--tag", tag, "-"], input=DOCKERFILE.encode(),
                       check=True)
    return tag


def library_problems(dynamic: str, symbols: str) -> list[str]:
    """What keeps the library from loading in Klipper's Python, from `readelf -d` and `readelf --dyn-syms -W` of it:
    a shared library it needs, an undefined symbol outside LIBRARY_UNDEFINED, or exports other than `vo_bulk_`
    and `vo_sweep_` functions."""
    problems = []
    needed = [line.split("[", 1)[-1].rstrip("]") for line in dynamic.splitlines() if "(NEEDED)" in line]
    if needed:
        problems.append(f"it needs {', '.join(needed)}, which glibc's loader won't find on the printers; nothing in "
                        f"{LIBRARY_PACKAGE} may link a C library")
    exported = []
    for line in symbols.splitlines():
        fields = line.split()
        if len(fields) < 8 or not fields[0].endswith(":") or not fields[0][:-1].isdigit():
            continue
        kind, binding, index, name = fields[3], fields[4], fields[6], fields[7].split("@", 1)[0]
        if binding == "LOCAL" or not name:
            continue
        if index == "UND":
            if name not in LIBRARY_UNDEFINED:
                problems.append(f"it leaves {name} to the process that loads it")
        elif name.startswith(LIBRARY_EXPORT_PREFIXES) and kind == "FUNC":
            exported.append(name)
        else:
            problems.append(f"it exports {name}, which isn't one of the library's functions")
    if not exported:
        problems.append("it exports none of the library's functions")
    return problems


def build(output_dir: Path, repo: Path = REPO_ROOT, package: str = "vo-services") -> Path:
    """Build the program and the Klipper library into output_dir and return the program's path."""
    if shutil.which("docker") is None:
        raise SystemExit("docker is required")
    if pinned_toolchain() != TOOLCHAIN:
        raise SystemExit(f"rust/rust-toolchain.toml names {pinned_toolchain()}, but the build image carries {TOOLCHAIN}")
    image = build_image()
    cargo_home = cache_dir("cargo")
    cargo_home.mkdir(parents=True, exist_ok=True)
    output_dir.mkdir(parents=True, exist_ok=True)
    rustflags = " ".join((
        "--remap-path-prefix=/repo/rust=rust",
        "--remap-path-prefix=/cargo=cargo",
        "--remap-path-prefix=/tmp/target=target",
    ))
    library_rustflags = " ".join((
        "-C target-feature=-crt-static",
        "--remap-path-prefix=/repo/rust=rust",
        "--remap-path-prefix=/cargo=cargo",
        "--remap-path-prefix=/tmp/library-target=target",
    ))
    subprocess.run(
        [
            "docker", "run", "--rm", "--platform", "linux/arm64",
            "--user", f"{os.getuid()}:{os.getgid()}",
            # The checkout, read-only, for the files the VO screen builds in from outside rust/.
            "-v", f"{repo}:/repo:ro",
            "-v", f"{cargo_home}:/cargo",
            "-v", f"{output_dir.resolve()}:/out",
            "-e", "CARGO_HOME=/cargo",
            "-e", "CARGO_TARGET_DIR=/tmp/target",
            "-e", "HOME=/tmp",
            # The image's toolchain, without the components rust-toolchain.toml asks for on the host.
            "-e", f"RUSTUP_TOOLCHAIN={TOOLCHAIN}",
            "-e", f"TARGET={TARGET}",
            "-e", f"PACKAGE={package}",
            "-e", f"CARGO_TARGET_{TARGET.upper().replace('-', '_')}_RUSTFLAGS={rustflags}",
            "-e", f"LIBRARY_PACKAGE={LIBRARY_PACKAGE}",
            "-e", f"LIBRARY_RUSTFLAGS={library_rustflags}",
            "-e", "SOURCE_DATE_EPOCH=1764979200",
            "-e", "CARGO_INCREMENTAL=0",
            "-e", "CARGO_TERM_COLOR=never",
            image, "sh", "-c", BUILD_SCRIPT,
        ],
        check=True,
    )
    return output_dir / package


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--install", action="store_true",
                        help=f"copy the builds to {PROGRAM.relative_to(REPO_ROOT)} and {LIBRARY.relative_to(REPO_ROOT)} "
                             "instead of comparing with them")
    parser.add_argument("--output-dir", type=Path, help="keep the build here (default: a temporary directory)")
    parser.add_argument("--rebuild", action="store_true", help="build even when this source was built here before")
    args = parser.parse_args(argv)
    key = source_key()
    built_before = cache_dir("vo-services-builds") / key
    if not (args.install or args.output_dir or args.rebuild) and built_before.is_file():
        digests = dict(line.split(" ", 1) for line in built_before.read_text().splitlines() if " " in line)
        if set(digests) == {PROGRAM.name, LIBRARY.name}:
            print(f"vo-services {digests[PROGRAM.name]}, vo_klippy.so {digests[LIBRARY.name]} "
                  "(built from this source before; --rebuild builds them again)")
            return compare(digests[PROGRAM.name], digests[LIBRARY.name])
    with tempfile.TemporaryDirectory(prefix="vo-services-build-") as temporary:
        output_dir = args.output_dir or Path(temporary)
        built = build(output_dir)
        library = output_dir / LIBRARY.name
        digest, library_digest = sha256(built), sha256(library)
        print(f"vo-services {digest} ({built.stat().st_size} bytes)")
        print(f"vo_klippy.so {library_digest} ({library.stat().st_size} bytes)")
        problems = library_problems((output_dir / "vo_klippy.dynamic").read_text(),
                                    (output_dir / "vo_klippy.dyn-syms").read_text())
        if problems:
            print("vo_klippy.so can't load in Klipper's Python on the printers:", file=sys.stderr)
            for problem in problems:
                print(f"  - {problem}", file=sys.stderr)
            return 1
        built_before.parent.mkdir(parents=True, exist_ok=True)
        built_before.write_text(f"{PROGRAM.name} {digest}\n{LIBRARY.name} {library_digest}\n")
        if args.install:
            for source, destination in ((built, PROGRAM), (library, LIBRARY)):
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source, destination)
            if klipper_tree.VO_KLIPPY_SHA256 != library_digest:
                print(f"Set VO_KLIPPY_SHA256 in installer/runtime/klipper_tree.py to {library_digest!r}.",
                      file=sys.stderr)
            return 0
    return compare(digest, library_digest)


def compare(digest: str, library_digest: str) -> int:
    """0 when the committed program and library are the builds with these digests, and klipper_tree.py pins the
    library's."""
    status = 0
    for path, expected in ((PROGRAM, digest), (LIBRARY, library_digest)):
        if not path.is_file():
            print(f"{path.relative_to(REPO_ROOT)} is missing; run scripts/build_vo_services.py --install.",
                  file=sys.stderr)
            status = 1
        elif sha256(path) != expected:
            print(f"{path.relative_to(REPO_ROOT)} ({sha256(path)}) is not the build of rust/; "
                  "run scripts/build_vo_services.py --install and commit it.", file=sys.stderr)
            status = 1
    if klipper_tree.VO_KLIPPY_SHA256 != library_digest:
        print(f"installer/runtime/klipper_tree.py pins vo_klippy.so as {klipper_tree.VO_KLIPPY_SHA256!r}, but the build "
              f"is {library_digest!r}.", file=sys.stderr)
        status = 1
    return status


if __name__ == "__main__":
    raise SystemExit(main())
