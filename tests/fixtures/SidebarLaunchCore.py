#!/usr/bin/env python3
"""Codex app-server fixture. The test explicitly releases each history page."""

import json
import os
import sys
import threading
import time
from pathlib import Path


project = Path(sys.argv[-1]).resolve()
output_lock = threading.Lock()
event_lock = threading.Lock()


def row(index, cwd=project):
    return {
        "id": f"sidebar-{index}",
        "name": f"Session {index}",
        "cwd": str(cwd),
        "model": "fixture-model",
        "updatedAt": 1_800_000_000 + (index if (project / "reverse-order").exists() else -index),
        "status": {"type": "idle"},
    }


def wait_for_release(name):
    (project / f"request-{name}").touch()
    deadline = time.monotonic() + 15
    while not (project / f"release-{name}").exists():
        if time.monotonic() >= deadline:
            raise TimeoutError(f"Test did not release {name}")
        time.sleep(0.01)


def record_event(method, params, kind):
    event = {"kind": kind, "method": method, "params": params,
             "pid": os.getpid(), "time": time.monotonic()}
    with event_lock, (project / "rpc-events").open("a", encoding="utf-8") as stream:
        stream.write(json.dumps(event) + "\n")


def send_response(packet):
    with output_lock:
        print(json.dumps(packet), flush=True)


def page(params):
    number = 2 if params.get("cursor") else 1
    wait_for_release(number)
    if number == 2 and (project / "fail").exists():
        return {"error": {"code": -32603, "message": "fixture history unavailable"}}
    count = int((project / "count").read_text())
    indices = range(count)
    if (project / "reverse-order").exists():
        indices = indices[::-1]
    rows = [row(index) for index in (indices[:100] if number == 1 else indices[100:])]
    worktree_path = project / "worktree-path"
    cwd_filter = params.get("cwd", [])
    if isinstance(cwd_filter, str):
        cwd_filter = [cwd_filter]
    if (project / "include-worktree").exists() and worktree_path.exists():
        path = Path(worktree_path.read_text()).resolve()
        if os.path.realpath(path) in {os.path.realpath(value) for value in cwd_filter}:
            rows.append(row(9000, path))
    if number == 2 and rows:
        rows.extend([row(indices[99]), row(9999, project.parent)])
    return {"result": {"data": rows, "nextCursor": "second" if number == 1 and count > 100 else None}}


for line in sys.stdin:
    packet = json.loads(line)
    if "method" not in packet or "id" not in packet:
        continue
    method = packet["method"]
    params = packet.get("params", {})
    record_event(method, params, "request")
    response = {"result": {}}
    if method == "thread/list":
        response = page(params)
    elif method == "thread/start":
        if (project / "hold-start").exists():
            wait_for_release("start")
        index = int((project / "count").read_text())
        (project / "count").write_text(str(index + 1))
        response = {"result": {"thread": dict(row(index), turns=[]), "model": "fixture-model"}}
    elif method == "thread/items/list":
        item = {"id": "preview", "type": "agentMessage", "text": "Preview " + params["threadId"]}
        response = {"result": {"data": [{"turnId": "turn", "item": item}], "nextCursor": None}}
    elif method in ("thread/resume", "thread/read"):
        index = int(params["threadId"].split("-")[-1])
        if method == "thread/resume" and (project / "fail-resume").exists():
            (project / "fail-resume").unlink()
            response = {"error": {"code": -32603, "message": "fixture resume unavailable"}}
        else:
            response = {"result": {"thread": dict(row(index), turns=[]), "model": "fixture-model"}}
        if method == "thread/resume" and "error" not in response and (project / "hold-resume").exists():
            (project / "request-resume").touch()

            def delayed_response(packet=packet, response=response, method=method, params=params):
                wait_for_release("resume")
                record_event(method, params, "response")
                send_response(dict(response, id=packet["id"]))

            threading.Thread(target=delayed_response, daemon=True).start()
            continue
    record_event(method, params, "response")
    send_response(dict(response, id=packet["id"]))
