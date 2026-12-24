"""Reject illegal workspace dependency edges using Cargo's resolved manifest metadata."""

import json
import subprocess
import sys
from pathlib import Path

# The bootstrap crate is only a composition root; it cannot be imported by any layer.
ALLOWED = {
    "contract": set(),
    "infrastructure": {"contract"},
    "domain": {"infrastructure", "contract"},
    "service": {"domain", "contract"},
    "entry": {"service", "contract"},
    "bootstrap": {"entry", "service", "domain", "infrastructure", "contract"},
}


def violations(metadata):
    """Return deterministic diagnostics for every forbidden local dependency."""
    members = set(metadata["workspace_members"])
    packages = [item for item in metadata["packages"] if item["id"] in members]
    layers = {
        item["name"]: item.get("metadata", {}).get("co-partner", {}).get("layer")
        for item in packages
    }
    errors = []
    for package in packages:
        name = package["name"]
        layer = layers[name]
        if layer not in ALLOWED:
            errors.append(f"{name}: unclassified architecture layer {layer!r}")
            continue
        for dependency in package["dependencies"]:
            target = dependency["name"]
            if target not in layers and dependency.get("path") is None:
                continue  # External registry dependency, not an internal business component.
            if target not in layers:
                errors.append(f"{name}: local dependency {target} is not classified in the workspace")
            elif layers[target] not in ALLOWED[layer]:
                errors.append(f"{name} ({layer}) -> {target} ({layers[target]}): forbidden dependency")
    return sorted(errors)


def main():
    root = Path(__file__).resolve().parent.parent
    result = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=root, text=True, capture_output=True, check=True,
    )
    errors = violations(json.loads(result.stdout))
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print("Architecture dependency gate passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
