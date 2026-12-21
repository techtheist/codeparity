"""Run isolated cases against the native engine. Reuse one Rust process in each worker."""
import atexit
import json
import os
from pathlib import Path
import subprocess

_driver = None
_pid = None


def close():
    global _driver
    if _driver is not None and os.getpid() == _pid:
        _driver.stdin.close()
        _driver.wait()
        _driver.stdout.close()
        _driver = None


atexit.register(close)


def audit(root, comments=False):
    global _driver, _pid
    if _driver is None or _pid != os.getpid():
        binary = Path(__file__).resolve().parents[2] / "target/release/examples/evaluate"
        _driver = subprocess.Popen([os.environ.get("CODEPARITY_EVALUATE", binary)],
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        _pid = os.getpid()
    _driver.stdin.write(json.dumps([str(root.resolve()), comments]) + "\n")
    _driver.stdin.flush()
    line = _driver.stdout.readline()
    if not line:
        raise RuntimeError(f"Native evaluator exited with status {_driver.wait()}")
    return json.loads(line)
