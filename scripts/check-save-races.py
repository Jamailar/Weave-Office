#!/usr/bin/env python3
"""Exercise concurrent saves using throwaway files on Linux.

In swap mode, a writer ignoring the editor's lock replaces the target when
inotify sees it opened for the last check. The writer may arrive too late
to affect the save. Its bytes and file identity must survive either way.
In writers mode, four processes edit distinct paragraphs of one file.
Every edit reported as successful must be present in the final document.
In merge mode, four processes try to create the same new output from
different drafts. Exactly one must succeed and publish its complete result.
Run on a local filesystem supporting RENAME_EXCHANGE, such as ext4.
"""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import ctypes
import json
import os
from pathlib import Path
import random
import select
import struct
import subprocess
import sys
import tempfile
import time


IN_CREATE = 0x100
IN_OPEN = 0x20
EVENT = struct.Struct("iIII")


def watch(folder):
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "inotify_init1")
    if libc.inotify_add_watch(fd, os.fsencode(folder), IN_CREATE | IN_OPEN) < 0:
        error = ctypes.get_errno()
        os.close(fd)
        raise OSError(error, "inotify_add_watch")
    return fd


def replace_on_final_open(child, fd, target, incoming):
    staged = False
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        # Drain events even if the child completed before we were scheduled.
        if not select.select([fd], [], [], 0.05)[0]:
            if child.poll() is not None:
                break
            continue
        events = os.read(fd, 8192)
        offset = 0
        while offset < len(events):
            _, mask, _, length = EVENT.unpack_from(events, offset)
            offset += EVENT.size
            name = events[offset:offset + length].rstrip(b"\0")
            offset += length
            if mask & IN_CREATE and name.startswith(b".weave-"):
                staged = True
            if staged and mask & IN_OPEN and name == os.fsencode(target.name):
                os.replace(incoming, target)
                return
    raise RuntimeError("did not observe the final open of the staged save")


def check(binary, folder, copy, size):
    target = folder / "file.txt"
    source = folder / "source.txt"
    incoming = folder / "external.txt"
    source.write_bytes(b"origin\n")
    target.write_bytes(b"a" * size)
    external = b"b" * size
    incoming.write_bytes(external)
    original = target.stat()
    os.utime(incoming, ns=(original.st_atime_ns, original.st_mtime_ns))
    expected = incoming.stat()
    command = [binary, "set", source if copy else target, "/body/p[1]", "text=edited", "--json"]
    if copy:
        command.extend(["--out", target])
    fd = watch(folder)
    try:
        with subprocess.Popen(command, cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
            try:
                replace_on_final_open(child, fd, target, incoming)
                out, err = child.communicate(timeout=90)
            finally:
                if child.poll() is None:
                    child.kill()
    finally:
        os.close(fd)
    if not os.path.samestat(target.stat(), expected) or target.read_bytes() != external:
        raise RuntimeError(f"external file was overwritten ({size} bytes, copy={copy})")
    if source.read_bytes() != b"origin\n" or any(folder.glob(".weave-*")):
        raise RuntimeError("source changed or staging was not cleaned up")
    result = json.loads(out)
    if child.returncode == 0 and result["ok"]:
        return "external write finished last"
    if child.returncode != 0 and result.get("error", {}).get("code") == "file_changed":
        return "save refused"
    raise RuntimeError((out + err)[:500].decode(errors="replace"))


def writers(binary, folder, rounds):
    rng = random.Random(416)
    counts = Counter()
    lost = 0
    target = folder / "四方报价.txt"

    def edit(index, value):
        command = [binary, "set", target, f"/body/p[{index + 1}]", f"text={value}", "--json"]
        result = subprocess.run(command, cwd=folder, capture_output=True, timeout=120)
        data = json.loads(result.stdout)
        if result.returncode == 0 and data["ok"]:
            return "ok"
        error = data.get("error", {})
        code = error.get("code")
        if result.returncode == 1 and code in ("file_busy", "file_changed"):
            return code
        if result.returncode == 1 and code == "io" and "changed" in error.get("message", ""):
            return "changed while reading"
        raise RuntimeError((result.stdout + result.stderr)[:500].decode(errors="replace"))

    with ThreadPoolExecutor(max_workers=4) as pool:
        for trial in range(rounds):
            lines = [f"original-{i}" for i in range(4)]
            suffix = "内容 Data " * (2_000 if trial % 3 == 0 else 12_000)
            target.write_bytes("\r\n".join([*lines, suffix]).encode())
            values = [f"edited-{trial}-{i}" for i in range(4)]
            order = list(range(4))
            rng.shuffle(order)
            futures = {}
            for i in order:
                # Also cover a client starting after a previous one finished.
                if trial % 4 == 1 and len(futures) == 3:
                    futures[order[0]].result()
                futures[i] = pool.submit(edit, i, values[i])
            results = [futures[i].result() for i in range(4)]
            counts.update(results)
            actual = target.read_bytes().decode().split("\r\n")
            if "ok" not in results or len(actual) != 5 or actual[-1] != suffix or any(folder.glob(".weave-*")):
                raise RuntimeError(f"unexpected output or no successful writer in round {trial + 1}: {results}")
            for i, status in enumerate(results):
                if status == "ok" and actual[i] == lines[i]:
                    lost += 1
                elif actual[i] != (values[i] if status == "ok" else lines[i]):
                    raise RuntimeError(f"unexpected text in round {trial + 1}, paragraph {i + 1}")
    print("concurrent writers", dict(counts), "missing successful edits", lost)
    if lost:
        raise RuntimeError("one or more successful edits were lost")


def merge_writers(binary, folder, rounds):
    base, peer, out = [folder / name for name in ("原稿.md", "审阅稿.md", "合并.md")]
    drafts = [folder / f"编辑稿{i}.md" for i in range(4)]
    marker = "采购清单 12345\n" * 4000
    base.write_bytes(f"价格\n{marker}待确认\n".encode())
    peer.write_bytes(f"价格\n{marker}已确认\n".encode())
    clean = {p: p.read_bytes() for p in (base, peer)}

    def publish(draft):
        command = [binary, "merge", base, draft, peer, "--out", out, "--json", "--limit=1"]
        result = subprocess.run(command, cwd=folder, capture_output=True, timeout=60)
        reply = json.loads(result.stdout)
        if result.returncode == 0 and reply["ok"] and reply["data"]["written"]:
            return True
        if result.returncode == 1 and reply["error"]["code"] == "exists":
            return False
        raise RuntimeError((result.stdout + result.stderr)[:500].decode(errors="replace"))

    with ThreadPoolExecutor(max_workers=len(drafts)) as pool:
        for trial in range(rounds):
            for i, draft in enumerate(drafts):
                text = f"价格 {trial}-{i}\n{marker}待确认\n".replace("\n", "\r\n")
                clean[draft] = b"\xff\xfe" + text.encode("utf-16-le")
                draft.write_bytes(clean[draft])
            stamps = {p: p.stat().st_mtime_ns for p in clean}
            winners = list(pool.map(publish, drafts))
            if sum(winners) != 1:
                raise RuntimeError(f"expected exactly one new file in round {trial}: {winners}")
            expected = f"价格 {trial}-{winners.index(True)}\n{marker}已确认\n".replace("\n", "\r\n")
            if out.read_bytes() != b"\xff\xfe" + expected.encode("utf-16-le"):
                raise RuntimeError(f"incomplete or incorrect winning copy in round {trial}")
            if any(p.read_bytes() != clean[p] or p.stat().st_mtime_ns != stamps[p] for p in clean):
                raise RuntimeError(f"input was modified in round {trial}")
            out.unlink()
            if set(folder.iterdir()) != set(clean):
                raise RuntimeError(f"unexpected file or staging directory in round {trial}")
    print(f"Concurrent merges: {rounds} complete winners, {rounds * 3} existing-file refusals.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--mode", choices=("swap", "writers", "merge"), default="swap")
    parser.add_argument("--rounds", type=int, default=30, help="writer groups or swaps per output mode")
    args = parser.parse_args()
    if sys.platform != "linux" or args.rounds < 1:
        parser.error("requires Linux and at least one round")
    binary = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="weave-races-") as folder:
        if args.mode == "merge":
            merge_writers(binary, Path(folder), args.rounds)
            return
        if args.mode == "writers":
            writers(binary, Path(folder), args.rounds)
            return
        for copy in (False, True):
            counts = Counter()
            for i in range(args.rounds):
                size = (512, 2048, 8192)[i % 3] * 1024
                counts[check(binary, Path(folder), copy, size)] += 1
            print("--out" if copy else "in-place", dict(counts), flush=True)


if __name__ == "__main__":
    main()
