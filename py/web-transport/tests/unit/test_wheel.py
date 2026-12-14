import subprocess
import sys
from pathlib import Path

import pytest


def test_wheel_imports_through_symlink(pytestconfig, tmp_path):
    if not pytestconfig.getoption("--installed-wheel"):
        pytest.skip("requires the installed wheel")

    venv = tmp_path / "venv"
    venv.symlink_to(sys.prefix, target_is_directory=True)
    # Keep the working directory on sys.path so a source file can shadow the wheel.
    command = [
        venv / Path(sys.executable).relative_to(sys.prefix),
        "-E",
        "-s",
        "-m",
        "pytest",
        "--installed-wheel",
        "--import-mode=importlib",
        "--collect-only",
        Path(__file__).resolve(),
    ]
    subprocess.run(command, cwd=tmp_path, check=True)

    shadow = tmp_path / "web_transport.py"
    shadow.touch()
    result = subprocess.run(command, cwd=tmp_path, capture_output=True, text=True)
    assert result.returncode == pytest.ExitCode.USAGE_ERROR
    expected = f"web_transport loaded outside installed wheel: {shadow.resolve()}"
    assert expected in result.stderr
