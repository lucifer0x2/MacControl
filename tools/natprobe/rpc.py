"""Control channel: drive a UdpAgent in-process or over ssh stdio.

The remote agent speaks line-delimited JSON on stdin/stdout, so the only
thing the two machines need for signalling is an ssh connection.
"""
import json
import os
import shlex
import subprocess
import sys
from pathlib import Path

from .agent import UdpAgent

OPS = {
    "open", "stun", "stun_each", "send", "events", "close",
    "flow_send", "flow_status", "flow_stats", "tunnel_start", "tunnel_stats",
}
SSH_OPTS = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]


def _dispatch(agent, op, args):
    if op not in OPS:
        raise ValueError(f"unknown op: {op}")
    return getattr(agent, op)(**args)


def serve_stdio():
    """Run an agent that answers requests arriving on stdin."""
    agent = UdpAgent()
    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            request = json.loads(line)
            reply = {"ok": True, "result": _dispatch(agent, request["op"], request.get("args", {}))}
        except Exception as exc:  # report every failure to the caller
            reply = {"ok": False, "error": repr(exc)}
        sys.stdout.write(json.dumps(reply) + "\n")
        sys.stdout.flush()


class LocalEndpoint:
    def __init__(self, name):
        self.name = name
        self._agent = UdpAgent()

    def call(self, op, **args):
        # Round-trip through JSON so both endpoint kinds return the same types.
        return json.loads(json.dumps(_dispatch(self._agent, op, args)))

    def close(self):
        self._agent.close()


class RemoteEndpoint:
    def __init__(self, name, host, remote_dir, python="/usr/bin/python3"):
        self.name = name
        command = f"cd {shlex.quote(remote_dir)} && exec {python} -u -m natprobe agent"
        self._proc = subprocess.Popen(
            ["ssh", *SSH_OPTS, host, command],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )

    def call(self, op, **args):
        self._proc.stdin.write(json.dumps({"op": op, "args": args}) + "\n")
        self._proc.stdin.flush()
        while True:
            line = self._proc.stdout.readline()
            if not line:
                raise RuntimeError(f"{self.name}: agent connection closed")
            if line.startswith("{"):
                break
        reply = json.loads(line)
        if not reply["ok"]:
            raise RuntimeError(f"{self.name}: {reply['error']}")
        return reply["result"]

    def close(self):
        try:
            self.call("close")
        except (RuntimeError, OSError):
            pass
        self._proc.stdin.close()
        self._proc.wait(timeout=10)


def deploy(host, remote_dir):
    """Copy this package to the remote machine."""
    package = Path(__file__).resolve().parent
    env = dict(os.environ, COPYFILE_DISABLE="1")  # no AppleDouble files
    archive = subprocess.run(
        ["tar", "-C", str(package.parent), "--exclude", "__pycache__", "-cf", "-", package.name],
        check=True,
        capture_output=True,
        env=env,
    ).stdout
    target = shlex.quote(remote_dir)
    subprocess.run(
        ["ssh", *SSH_OPTS, host, f"mkdir -p {target} && tar -xf - -C {target}"],
        input=archive,
        check=True,
    )
