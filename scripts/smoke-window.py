#!/usr/bin/env python3
"""Exercise three real frames and settings persistence in disposable profiles."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def profile(root: Path, *, no_home: bool = False):
    home = root / "旧目录"
    home.mkdir(parents=True)
    env = dict(os.environ, HOME=str(home))
    if os.name == "nt":
        local = root / "应用数据"
        local.mkdir()
        env["LOCALAPPDATA"] = str(local)
        if no_home:
            # v0.1.5 used the OS temp directory when launched from Explorer
            # without a HOME variable. Do not touch the real user's temp data.
            env.pop("HOME")
            env.update(TEMP=str(home), TMP=str(home))
        current = local / "Weave Office"
    elif sys.platform == "darwin":
        current = home / "Library/Application Support/Weave Office"
    elif sys.platform == "linux":
        env.update(XDG_CONFIG_HOME=str(root / "配置"), XDG_STATE_HOME=str(root / "状态"))
        current = Path(env["XDG_CONFIG_HOME"]) / "weave-office"
    else:
        raise RuntimeError("Expected Windows, macOS or Linux")
    legacy = home / "Library/Application Support/Weave Office/settings.json"
    return env, current / "settings.json", legacy


def launch(binary: Path, env, current: Path, expected):
    subprocess.run([binary, "--smoke-startup"], env=env, check=True, timeout=90)
    settings = json.loads(current.read_bytes())
    # A clean exit must write this key back even when it was absent or
    # when the old profile still holds entries after history was disabled.
    if settings.get("recent") != []:
        raise ValueError(f"Expected a saved profile with an empty recent list in {current}")
    for key, value in expected.items():
        if settings.get(key) != value:
            raise ValueError(f"{key} in {current} was {settings.get(key)!r}, expected {value!r}")


def check(binary: Path, root: Path):
    env, current, _ = profile(root / "新用户")
    launch(binary, env, current, {
        "scale": 1, "theme": "light", "language": "zh-hans",
        "pinned": [], "remember_recent": True,
    })
    print("First launch wrote the default profile", flush=True)
    # Use paths that do not exist. History is local metadata, so losing
    # access to a folder must not silently unpin a document.
    pin = str(current.parent / "项目 A" / "合同.docx")
    preferences = {
        "scale": 1.27, "theme": "dark", "language": "en",
        "remember_recent": False, "pinned": [pin], "history_revision": 5,
    }
    stale = dict(preferences, pinned=[pin, pin, ""], recent=[str(current.parent / "old.txt")])
    current.write_text(json.dumps(stale), encoding="utf-8")
    launch(binary, env, current, preferences)
    launch(binary, env, current, preferences)
    print("Reopened 127% scale and pins without restoring disabled history", flush=True)
    for no_home in ([False, True] if os.name == "nt" else [False]):
        env, current, legacy = profile(root / ("临时目录" if no_home else "升级用户"), no_home=no_home)
        legacy.parent.mkdir(parents=True)
        previous = {"scale": 1.25, "theme": "dark", "language": "en"}
        original = json.dumps(previous).encode("utf-8")
        legacy.write_bytes(original)
        launch(binary, env, current, dict(previous, pinned=[], remember_recent=True))
        if legacy != current:
            # After migration the old settings should never win over a new
            # preference or be overwritten by a subsequent startup.
            changed = dict(previous, scale=1.5, language="zh-hans")
            current.write_text(json.dumps(changed), encoding="utf-8")
            launch(binary, env, current, changed)
            if legacy.read_bytes() != original:
                raise ValueError("The previous version's settings changed")
        print(f"Reopened custom settings (HOME present: {'HOME' in env})", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="weave-window-") as directory:
        check(args.binary.resolve(strict=True), Path(directory).resolve())
