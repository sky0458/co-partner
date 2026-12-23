"""Regression tests describe the allowed architecture before implementation."""
import unittest

from architecture_gate import violations


def package(name, layer, dependencies=()):
    return {
        "id": name,
        "name": name,
        "metadata": {"co-partner": {"layer": layer}},
        "dependencies": [{"name": dependency, "path": f"/workspace/{dependency}"} for dependency in dependencies],
    }


def metadata(*packages):
    return {"packages": packages, "workspace_members": [item["id"] for item in packages]}


class ArchitectureGateTests(unittest.TestCase):
    def test_adjacent_layers_and_contracts_allowed(self):
        self.assertEqual([], violations(metadata(
            package("contract", "contract"),
            package("repository", "infrastructure", ["contract"]),
            package("domain", "domain", ["repository", "contract"]),
            package("service", "service", ["domain", "contract"]),
            package("entry", "entry", ["service", "contract"]),
        )))

    def test_skipped_layer_rejected(self):
        self.assertTrue(violations(metadata(
            package("repository", "infrastructure"),
            package("service", "service", ["repository"]),
        )))

    def test_reverse_dependency_rejected(self):
        self.assertTrue(violations(metadata(
            package("service", "service"),
            package("domain", "domain", ["service"]),
        )))

    def test_same_layer_dependency_rejected(self):
        self.assertTrue(violations(metadata(
            package("domain_a", "domain"),
            package("domain_b", "domain", ["domain_a"]),
        )))

    def test_contract_cannot_depend_on_business(self):
        self.assertTrue(violations(metadata(
            package("domain", "domain"),
            package("contract", "contract", ["domain"]),
        )))

    def test_unknown_local_dependency_rejected(self):
        self.assertTrue(violations(metadata(
            package("domain", "domain", ["unclassified"]),
        )))

    def test_missing_layer_rejected(self):
        self.assertTrue(violations(metadata(package("unclassified", ""))))

    def test_composition_root_cannot_be_used_by_business(self):
        self.assertTrue(violations(metadata(
            package("boot", "bootstrap"),
            package("service", "service", ["boot"]),
        )))


if __name__ == "__main__":
    unittest.main()
