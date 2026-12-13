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
        "id": "90000000-0000-4000-8000-000000009000" if index == 9000 else f"sidebar-{index}",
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


def history(thread_id):
    if thread_id not in ("sidebar-2", "sidebar-14", "sidebar-15", "sidebar-16"):
        return []
    # The last five items start in the middle of a command group.
    return [
        {"id": "first", "status": "completed", "items": [
            {"id": "question", "type": "userMessage", "content": [{"type": "text", "text": thread_id}]},
            {"id": "intro", "type": "agentMessage", "text": "Checking the files"},
            {"id": "start", "type": "subAgentActivity", "kind": "started", "agentPath": "/root/examples"},
            {"id": "one", "type": "commandExecution", "command": "ls", "status": "completed"},
            {"id": "two", "type": "commandExecution", "command": "pwd", "status": "completed"},
            {"id": "three", "type": "commandExecution", "command": "cat README", "status": "completed"},
            {"id": "done", "type": "subAgentActivity", "kind": "completed", "agentPath": "/root/examples"},
            {"id": "answer", "type": "agentMessage", "text": "Checked"},
        ]},
        {"id": "second", "status": "completed", "items": [
            {"id": "question", "type": "userMessage", "content": [{"type": "text", "text": "And next?"}]},
            {"id": "answer", "type": "agentMessage", "text": "All done"},
        ]},
    ]


def history_page(method, params):
    data = history(params["threadId"])
    if method == "thread/items/list":
        data = [{"turnId": turn["id"], "item": item} for turn in data for item in turn["items"]]
    if params["sortDirection"] == "desc":
        data.reverse()
    cursor = params.get("cursor", "0")
    if cursor == "fail-older":
        return {"error": {"code": -32603, "message": "older page unavailable"}}
    if params["threadId"] == "sidebar-16" and method == "thread/turns/list":
        # A completion for the same command can omit the original command text.
        items = next(turn for turn in data if turn["id"] == "first")["items"]
        items.insert(3, {"id": "one", "type": "commandExecution", "command": "ls", "status": "inProgress"})
        items[4] = {"id": "one", "type": "commandExecution", "aggregatedOutput": "README", "status": "completed"}
    if cursor == "redundant-0":
        cursor = "0"
    if cursor == "resume-1":
        send_response({"method": "thread/settings/updated", "params": {
            "threadId": params["threadId"], "threadSettings": {"model": "model-during-pagination"}}})
        cursor = "1"
    start = int(cursor)
    # Force the two turns onto separate pages even when the client asks for both.
    end = start + (1 if method == "thread/turns/list" else params["limit"])
    return {"result": {"data": data[start:end], "nextCursor": str(end) if end < len(data) else None}}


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
    elif method in ("thread/items/list", "thread/turns/list"):
        response = history_page(method, params)
        if (params["threadId"] == "sidebar-15" and method == "thread/turns/list"
                and "cursor" not in params and not (project / "fail-resume").exists()):
            def delayed_history(packet=packet, params=params):
                wait_for_release("stale-history")
                turns = history(params["threadId"])
                if params["sortDirection"] == "desc":
                    turns.reverse()
                send_response({"id": packet["id"], "result": {"data": turns, "nextCursor": None}})
                send_response({"method": "thread/settings/updated", "params": {
                    "threadId": params["threadId"], "threadSettings": {"model": "after-stale-history"}}})

            threading.Thread(target=delayed_history, daemon=True).start()
            continue
    elif method in ("thread/resume", "thread/read"):
        index = int(params["threadId"].split("-")[-1])
        if method == "thread/resume" and (project / "writer-busy").exists():
            response = {"error": {"code": -32603, "message": "already has an active writer"}}
        elif method == "thread/resume" and (project / "fail-resume").exists():
            (project / "fail-resume").unlink()
            response = {"error": {"code": -32603, "message": "fixture resume unavailable"}}
        else:
            turns = history(params["threadId"]) if method == "thread/resume" or params.get("includeTurns") else []
            result = {"thread": dict(row(index), turns=turns), "model": "fixture-model"}
            if method == "thread/resume" and index == 2:
                # Codex can return every turn and still provide a backwards cursor.
                result["turnsBackwardsCursor"] = "redundant-0"
            if method == "thread/resume" and index in (14, 15, 16):
                # The writer returns just the newest turn with a revised answer.
                turns[-1]["items"][-1]["text"] = "Updated during resume"
                result["thread"]["turns"] = turns[-1:]
                result["turnsBackwardsCursor"] = "fail-older" if index == 16 else "resume-1"
            response = {"result": result}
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
