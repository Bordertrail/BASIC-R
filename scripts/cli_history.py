"""Build named histories through the local Codex stdio server.

Only a new, isolated, signed-out profile is accepted. There is no turn/start,
no user prompt and no action on the user's history or account.
"""
import json
from pathlib import Path
import os
import selectors
import subprocess
import time
from uuid import UUID


def named_sessions(profile, project, env, count=2):
    assert profile == Path(env["CODEX_HOME"]) and not profile.is_symlink()
    assert sorted(x.name for x in profile.iterdir()) == ["config.toml"]
    assert profile.parent == project.parent == Path(env["HOME"]).parent
    assert 'base_url = "http://127.0.0.1:' in (profile / "config.toml").read_text()
    child = subprocess.Popen(
        ["codex", "app-server", "--listen", "stdio://"], cwd=project, env=env,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
    )
    serial = 0
    pending = bytearray()

    def rpc(method, params, notify=False):
        nonlocal serial
        serial += 1
        message = {"method": method, "params": params}
        if not notify:
            message["id"] = serial
        child.stdin.write((json.dumps(message) + "\n").encode())
        if notify:
            return
        deadline = time.monotonic() + 12
        with selectors.DefaultSelector() as selector:
            selector.register(child.stdout, selectors.EVENT_READ)
            while time.monotonic() < deadline:
                if b"\n" not in pending:
                    if not selector.select(max(0, deadline - time.monotonic())):
                        break
                    block = os.read(child.stdout.fileno(), 65536)
                    if not block:
                        raise RuntimeError("Local app-server exited")
                    pending.extend(block)
                    if len(pending) > 4 << 20:
                        raise ValueError("Oversized app-server response")
                    continue
                raw, _, remaining = pending.partition(b"\n")
                pending[:] = remaining
                result = json.loads(raw)
                if result.get("id") == serial and "method" not in result:
                    if "error" in result:
                        raise RuntimeError(result["error"])
                    return result.get("result")
            raise TimeoutError(method)

    ids = []
    try:
        rpc("initialize", {
            "clientInfo": {"name": "basic_r_fixture", "version": "1.0.0"},
            "capabilities": {"experimentalApi": True},
        })
        rpc("initialized", {}, notify=True)
        for index in range(1, count + 1):
            session = rpc("thread/start", {
                "cwd": str(project.resolve()), "modelProvider": "local_test",
                "sandbox": "read-only", "approvalPolicy": "never", "ephemeral": False,
            })
            thread = session["thread"]
            ident = str(UUID(thread["id"]))
            assert Path(thread["path"]).resolve().is_relative_to(profile.resolve())
            assert ident not in ids
            ids.append(ident)
            title = f"会话回放 {index}"
            rpc("thread/name/set", {"threadId": ident, "name": title})
            rpc("thread/inject_items", {
                "threadId": ident,
                "items": [{"type": "message", "role": "assistant",
                           "content": [{"type": "output_text", "text": title}]}],
            })
            loaded = rpc("thread/read", {"threadId": ident, "includeTurns": True})["thread"]
            assert (loaded["id"], loaded["name"]) == (ident, title)
    finally:
        child.stdin.close()
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.terminate()
            try:
                child.wait(timeout=3)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
        child.stdout.close()
    if child.returncode != 0:
        raise RuntimeError("Local app-server did not stop cleanly")
    return ids


def setup(workspace, project, env, phase):
    state = workspace / "state"
    snapshot = state / "workspaces.json"
    root = str(project.resolve())
    if phase == "initial":
        ids = named_sessions(workspace / "codex", project, env)
        state.mkdir()
        tabs = [dict(id=i, directory=root, codex=True, session=s) for i, s in enumerate(ids)]
        data = dict(version=1, recent=[root], layouts={},
                    browsers={root: dict(terminals=tabs, terminal=0)})
        snapshot.write_text(json.dumps(data))
        (workspace / "expected.json").write_text(json.dumps(ids))
    else:
        ids = json.loads((workspace / "expected.json").read_text())
        verify(workspace, project)
        if phase == "early":
            # A missing working directory must not free the reserved ID. The
            # existing layout alone must suffice even without a recent entry.
            data = json.loads(snapshot.read_text())
            data["recent"] = []
            tabs = data["browsers"][root]["terminals"]
            tabs[0]["directory"] = str(project.resolve() / "已移除的目录")
            tabs[0]["session"] = ids[1].upper()
            snapshot.write_text(json.dumps(data))
    env.update(WB_TEST_STATE=str(state), WB_CLI_HISTORY=phase,
               WB_HISTORY_IDS=",".join(ids))


def verify(workspace, project):
    ids = json.loads((workspace / "expected.json").read_text())
    root = str(project.resolve())
    snapshot = json.loads((workspace / "state/workspaces.json").read_text())
    browser = snapshot["browsers"][root]
    tabs = browser["terminals"]
    print("CLI history disk active=%d order=%s expected_ids=%s canonical=%s cwd=%s" % (
        browser["terminal"], [t["id"] for t in tabs],
        [str(t.get("session")).lower() == ids[t["id"]] for t in tabs],
        [t.get("session") == ids[t["id"]] for t in tabs],
        [t["directory"] == root for t in tabs]), flush=True)
    assert browser["terminal"] == 1
    assert [t["id"] for t in tabs] == [1, 0]
    assert [t["session"] for t in tabs] == ids[::-1]
    assert all(t["codex"] and t["directory"] == root for t in tabs)
    print("CLI history persisted=true distinct=true active=true", flush=True)
