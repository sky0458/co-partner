#!/usr/bin/env python3
"""Compile production modules against their permitted adjacent dependencies only."""

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EDGES = {
    "contracts": (),
    "repository": ("contracts",),
    "manager": ("contracts",),
    "domain": ("contracts", "repository", "manager"),
    "service": ("contracts", "domain"),
    "controller": ("contracts", "service"),
}
# Internal dependencies are supplied by the preceding compilation. A third-party
# adapter must not give the service layer direct database or transport access.
EXTERNAL = {
    "contracts": "serde serde_json schemars",
    "domain": "serde serde_json sha2 hmac base64 hex uuid chrono url tokio",
    "service": "serde_json",
    "controller": "rmcp serde serde_json schemars uuid chrono tokio axum tower url base64 rpassword zeroize rustix",
    "repository": "async_trait sqlx chrono tokio serde serde_json sha2 argon2 jsonwebtoken base64 getrandom subtle zeroize uuid hex url rustix",
    "manager": "async_trait chrono tokio serde serde_json sha2 hex reqwest url rustix uuid",
}


def source_errors(packages, roots, dependencies):
    errors = []
    if packages != ["co-partner"]:
        errors.append("expected one co-partner package")
    if any(d.get("path") for d in dependencies):
        errors.append("local package dependency outside the application")
    for name in sorted(roots - EDGES.keys() - {"main", "lib", "bootstrap"}):
        errors.append(f"unclassified source root {name}")
    return errors


def compiler_inputs(args):
    """Collect Cargo's actual resolved externs, cfgs and native library paths."""
    inputs = []
    external = {}
    for option, value in zip(args, args[1:]):
        if option in ("-L", "--cfg"):
            inputs.extend([option, value])
        if option == "--extern":
            external[value.split("=")[0]] = value
    for folder in sorted({Path(value.split("=", 1)[1]).parent for value in external.values() if "=" in value}):
        inputs.extend(["-L", f"dependency={folder}"])
    return inputs, external


def isolated_components(layer):
    """Compile one named capability at a time, without siblings or their wiring."""
    directory = ROOT / "src" / layer
    text = (directory / "mod.rs").read_text()
    declarations = re.findall(r"^mod (\w+);\n(?:pub )?use \1::(\w+|\*);", text, re.M)
    declared = re.findall(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)", text, re.M)
    if not declared or declared != [name for name, _ in declarations]:
        raise ValueError(f"{layer}: declare each private component next to its export")
    if not any(export != "*" for _, export in declarations):
        raise ValueError(f"{layer}: no independent components to check")
    if layer == "service" and any(export == "*" for _, export in declarations):
        raise ValueError("service: export each component by name")
    prelude = text[:re.search(r"^mod ", text, re.M).start()]
    modules = {name: f"mod {name}; use {name}::{export};" for name, export in declarations}
    shared = [modules[name] for name, export in declarations if export == "*"]
    for name, export in declarations:
        if export != "*":
            body = "\n".join([prelude, *shared, modules[name]])
            # Set the parent directory so Rust resolves both x.rs + x/child.rs
            # and x/mod.rs + x/child.rs exactly as in the full module tree.
            yield name, f'#[path = "{directory}"] mod {layer} {{\n{body}\n}}'


def compile_boundaries(rustc, args, output):
    flags, external = compiler_inputs(args)
    for layer, deps in EDGES.items():
        inputs = []
        imports = ""
        for dep in deps:
            inputs.extend(["--extern", f"boundary_{dep}={output}/libboundary_{dep}-gate.rmeta"])
            imports += f"use boundary_{dep}::{dep};\n"
        for name in EXTERNAL[layer].split():
            if name in external:
                inputs.extend(["--extern", external[name]])
        command = [rustc, "--edition=2021", "--crate-type=lib", "--emit=metadata",
                   "--out-dir", output, "-C", "extra-filename=-gate", "-L", f"dependency={output}", *flags, *inputs]
        # Unused imports and dead code are expected in a partial compilation.
        # Clippy checks the unmodified, complete build separately.
        root = ROOT / "src" / layer / "mod.rs"
        source = f'#[path = "{root}"] pub mod {layer};'
        units = [(layer, source)]
        if layer in ("domain", "service"):
            units.extend((f"{layer}_{name}", part) for name, part in isolated_components(layer))
        for name, unit in units:
            result = subprocess.run([*command, "--crate-name", "boundary_" + name, "-"],
                                    input="#![allow(unused)]\n" + imports + unit, text=True,
                                    stderr=subprocess.PIPE, close_fds=False)
            if result.returncode:
                sys.exit(f"Architecture violation or compile failure in {name}\n{result.stderr}")
    (output / "checked").touch()


def main():
    # A workspace wrapper receives the exact rustc flags for this feature set.
    # Other compiler invocations, including capability probes, pass through.
    if "CO_PARTNER_GATE_OUT" in os.environ:
        rustc, *args = sys.argv[1:]
        if "src/lib.rs" in args:
            compile_boundaries(rustc, args, Path(os.environ["CO_PARTNER_GATE_OUT"]))
        os.execvp(rustc, [rustc, *args])
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"], cwd=ROOT))
    packages = metadata["packages"]
    roots = {p.stem for p in (ROOT / "src").iterdir()}
    dependencies = [d for p in packages for d in p["dependencies"]]
    errors = source_errors([p["name"] for p in packages], roots, dependencies)
    if errors:
        sys.exit("\n".join(errors))
    (ROOT / "target").mkdir(exist_ok=True)
    for features in ([], ["--features", "qualification-fixtures"]):
        with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="gate_") as directory:
            out = Path(directory)
            env = dict(os.environ, RUSTC_WORKSPACE_WRAPPER=str(Path(__file__).resolve()),
                       CO_PARTNER_GATE_OUT=directory)
            # A unique metadata tag forces this check even if Cargo cached the library.
            subprocess.run(["cargo", "rustc", "--locked", "--lib", "--profile", "check",
                            *features, "--", "-C", "metadata=" + out.name],
                           cwd=ROOT, env=env, check=True)
            if not (out / "checked").exists():
                sys.exit("Cargo did not run the architecture checks")
    print("Layer and component compilation passed.")


if __name__ == "__main__":
    main()
