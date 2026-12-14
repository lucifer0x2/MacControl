"""natprobe: measure whether two machines can open a direct UDP path.

Usage (from the directory that contains this package):
    python3 -m natprobe run --peer user@host
    python3 -m natprobe bench --peer user@host --rates 5,10,20 --soak-seconds 300
    python3 -m natprobe forward --peer user@host --listen 5901 --target 127.0.0.1:5900
"""
import argparse
import json
import signal

from . import bench, forward, rpc, suite


def _port_range(text):
    low, _, high = text.partition(":")
    return int(low), int(high)


def _numbers(text):
    return [float(item) if "." in item else int(item) for item in text.split(",") if item]


def _add_common(command):
    command.add_argument("--peer", required=True, help="ssh destination of the other machine")
    command.add_argument("--remote-dir", default="/tmp/macremote-natprobe")
    command.add_argument("--no-deploy", action="store_true", help="peer already has the package")
    command.add_argument("--sockets", type=int, default=256, help="birthday: sockets on hard side")
    command.add_argument("--probes", type=int, default=2048, help="birthday: probes from easy side")
    command.add_argument("--port-range", type=_port_range, default=(1024, 65535), metavar="LOW:HIGH")
    command.add_argument("--json", metavar="PATH", help="also write the full report as JSON")


def main():
    parser = argparse.ArgumentParser(prog="natprobe", description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("agent", help="serve RPC requests on stdin/stdout")
    _add_common(commands.add_parser("run", help="classify both NATs and try to punch through"))
    benchmark = commands.add_parser("bench", help="measure the direct path under video-like load")
    _add_common(benchmark)
    benchmark.add_argument("--rates", type=_numbers, default=[], help="ramp steps in Mbps, both ways")
    benchmark.add_argument("--step", type=int, default=30, help="seconds per ramp step")
    benchmark.add_argument("--soak-mbps", type=float, default=20)
    benchmark.add_argument("--soak-seconds", type=int, default=0)
    benchmark.add_argument("--soak-from", choices=["peer", "local"], default="peer")
    benchmark.add_argument("--idle", type=_numbers, default=[], help="silent gaps to survive, seconds")
    forwarder = commands.add_parser("forward", help="carry a TCP port over the direct path")
    _add_common(forwarder)
    forwarder.add_argument("--listen", type=int, required=True, help="local TCP port to accept on")
    forwarder.add_argument("--target", required=True, metavar="HOST:PORT",
                           help="where the peer connects each forwarded connection")
    forwarder.add_argument("--report", type=int, default=10, help="seconds between status lines")
    forwarder.add_argument("--plain", action="store_true", help="do not encrypt (for comparisons)")
    args = parser.parse_args()

    if args.command == "agent":
        rpc.serve_stdio()
        return

    if not args.no_deploy:
        rpc.deploy(args.peer, args.remote_dir)
    local = rpc.LocalEndpoint("local")
    peer = rpc.RemoteEndpoint("peer", args.peer, args.remote_dir)
    try:
        if args.command == "bench":
            report = bench.run(local, peer, args)
        elif args.command == "forward":
            signal.signal(signal.SIGTERM, signal.default_int_handler)  # stop like Ctrl-C
            report = forward.run(local, peer, args)
        else:
            report = suite.run_all(local, peer, args.sockets, args.probes, args.port_range)
    finally:
        local.close()
        peer.close()
    if args.json:
        with open(args.json, "w") as handle:
            json.dump(report, handle, indent=2)


if __name__ == "__main__":
    main()
