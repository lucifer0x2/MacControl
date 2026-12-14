"""Forward a local TCP port to a port on the peer over the direct UDP path."""
import time

from . import bench, secure


def _say(text=""):
    print(text, flush=True)


def _mbps(now, before, key, seconds):
    earlier = before["bytes"][key] if before else 0
    return round((now["bytes"][key] - earlier) * 8 / seconds / 1e6, 2)


def _resent_pct(now, before):
    sent = now["totals"]["sent"] - (before["totals"]["sent"] if before else 0)
    again = now["totals"]["resent"] - (before["totals"]["resent"] if before else 0)
    return round(100.0 * again / sent, 2) if sent else 0.0


def _line(now, before, seconds):
    local, peer = now["local"], now["peer"]
    was_local, was_peer = (before["local"], before["peer"]) if before else (None, None)
    stream = peer["streams"][0] if peer["streams"] else {}
    return (
        f"  conns {local['connections']} | "
        f"peer->local {_mbps(local, was_local, 'out', seconds):>6} Mbps "
        f"(resent {_resent_pct(peer, was_peer)}%, timeouts {peer['totals']['timeouts']}) | "
        f"local->peer {_mbps(peer, was_peer, 'out', seconds):>6} Mbps "
        f"(resent {_resent_pct(local, was_local)}%, timeouts {local['totals']['timeouts']}) | "
        f"ping {local['ping_ms']} ms | peer est {round(stream.get('rate_pps', 0) * 1200 * 8 / 1e6, 1)} Mbps "
        f"cap {stream.get('cap')} srtt {stream.get('srtt_ms')} ms | "
        f"silent {local['silent_s']}/{peer['silent_s']} s"
        + (f" | {', '.join(local['tls'])}" if local["tls"] else "")
    )


def run(local, peer, args):
    host, _, port = args.target.rpartition(":")
    # One throwaway identity per run; it reaches the peer over the ssh channel.
    identity = None if args.plain else secure.new_identity()
    path = bench.connect(local, peer, args.sockets, args.probes, args.port_range)
    _say(f"direct path: {path['public']}  rtt {path['rtt_ms']} ms")
    peer.call("tunnel_start", sid=path["sids"]["peer"], dest=path["public"]["local"],
              target=[host or "127.0.0.1", int(port)], identity=identity)
    local.call("tunnel_start", sid=path["sids"]["local"], dest=path["public"]["peer"],
               listen=args.listen, identity=identity)
    mode = "NOT encrypted" if args.plain else "TLS, pinned one-time certificate"
    _say(f"forwarding 127.0.0.1:{args.listen} -> peer {args.target} ({mode}); Ctrl-C stops")
    before = None
    try:
        while True:
            time.sleep(args.report)
            now = {"local": local.call("tunnel_stats"), "peer": peer.call("tunnel_stats")}
            _say(_line(now, before, args.report))
            before = now
    except KeyboardInterrupt:
        _say("stopped")
    return {"path": path, "last": before}
