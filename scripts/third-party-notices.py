#!/usr/bin/python3
"""Collect the license texts of what is linked into the programs.

    scripts/third-party-notices.py DIRECTORY

Writes THIRD-PARTY-NOTICES.txt for the crates, and copies the notices of Rust's
standard library, which come with the compiler. Fails when a crate has no
license text, so that no new dependency is released without its notice.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import textwrap

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# The packages they come from.
PROGRAMS = ("macremote-host", "macremote-viewer")
TARGET = "aarch64-apple-darwin"
LICENSE_FILE = re.compile(r"(un)?licen[sc]e|copying|copyright|notice", re.IGNORECASE)
SOURCE_CODE = (".rs", ".c", ".h", ".py")
# Crates that are published without a license text, by repository. The text is
# the one their repository has.
SUPPLIED = {"https://github.com/madsmtm/objc2": "objc2-MIT.txt"}


def output_of(*command):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, universal_newlines=True).stdout


def linked_crates():
    """Other people's crates in the programs: no build tools, no macros."""
    metadata = json.loads(output_of(
        "cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET,
        "--manifest-path", os.path.join(ROOT, "Cargo.toml")))
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    waiting = [key for key, package in packages.items() if package["name"] in PROGRAMS]
    found = set()
    while waiting:
        key = waiting.pop()
        if key in found or any("proc-macro" in target["kind"] for target in packages[key]["targets"]):
            continue
        found.add(key)
        waiting += [needed["pkg"] for needed in nodes[key]["deps"]
                    if any(kind["kind"] is None for kind in needed["dep_kinds"])]
    others = [packages[key] for key in found if key not in metadata["workspace_members"]]
    return sorted(others, key=lambda package: (package["name"], package["version"]))


def license_files(crate):
    """Also those of code a crate has taken from elsewhere, in its subdirectories."""
    top = os.path.dirname(crate["manifest_path"])
    files = sorted(os.path.join(directory, name) for directory, _, names in os.walk(top) for name in names
                   if LICENSE_FILE.match(name) and not name.endswith(SOURCE_CODE))
    if not files and crate["repository"] in SUPPLIED:
        files = [os.path.join(ROOT, "scripts", "notices", SUPPLIED[crate["repository"]])]
    return files


def notices(crates):
    """The document: a list of the crates, then every text once with the crates it is for."""
    texts, missing = {}, []
    for crate in crates:
        name = "{name} {version}".format(**crate)
        files = license_files(crate)
        if not files:
            missing.append(name)
        for path in files:
            with open(path, encoding="utf-8") as file:
                text = file.read().strip("\n")
            # The same text is often wrapped differently.
            names = texts.setdefault("".join(text.split()), (text, []))[1]
            if name not in names:
                names.append(name)
    if missing:
        sys.exit("no license text found for: " + ", ".join(missing))
    parts = ["MacControl contains the open source software listed here, under the licenses that follow.\n"]
    parts += ["{name} {version}: {license}, {repository}".format(**crate) for crate in crates]
    for text, names in texts.values():
        parts += ["", "=" * 80, textwrap.fill(", ".join(names), 80), "-" * 80, "", text]
    return "\n".join(parts) + "\n"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    directory = sys.argv[1]
    crates = linked_crates()
    with open(os.path.join(directory, "THIRD-PARTY-NOTICES.txt"), "w", encoding="utf-8") as file:
        file.write(notices(crates))
    sysroot = output_of("rustc", "--print", "sysroot").strip()
    shutil.copy(os.path.join(sysroot, "share/doc/rust/COPYRIGHT-library.html"),
                os.path.join(directory, "RUST-STANDARD-LIBRARY.html"))
    print("collected the notices of {} crates".format(len(crates)))


if __name__ == "__main__":
    main()
