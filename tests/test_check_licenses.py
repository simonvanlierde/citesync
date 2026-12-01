"""scripts/check_licenses.py: which SPDX expressions the licence gate lets through."""

import importlib.util
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "check_licenses.py"
_spec = importlib.util.spec_from_file_location("check_licenses", SCRIPT)
assert _spec is not None
assert _spec.loader is not None
check_licenses = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(check_licenses)


@pytest.mark.parametrize(
    ("expression", "verdict"),
    [
        ("MIT", True),
        ("mit", True),
        ("GPL-3.0-only", False),
        ("MIT OR GPL-3.0-only", True),
        ("MIT AND GPL-3.0-only", False),
        ("GPL-3.0-only OR MIT AND Apache-2.0", True),  # AND binds tighter than OR
        ("(GPL-3.0-only OR MIT) AND GPL-2.0-only", False),
        ("Apache-2.0 WITH LLVM-exception", True),
        ("GPL-2.0-only WITH Classpath-exception-2.0", False),  # the exception never decides
        ("MIT with restrictions", False),  # lower-case "with" is prose
        ("(MIT", False),
        ("MIT OR", False),
        ("", False),
    ],
)
def test_allowed(expression: str, verdict: object) -> None:
    assert check_licenses.allowed(expression) is verdict
