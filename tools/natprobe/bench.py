"""Throughput, loss and lifetime measurements over a direct UDP path."""
import time

from . import scenarios
from .scenarios import _events


def _say(text=""):
    print(text, flush=True)


def connect(local, peer, sockets, probes, port_range):
    """Open a direct path; returns each side's socket and public address."""
    maps = {ep.name: scenarios.mapping(ep) for ep in (local, peer)}
    hard = [ep for ep in (local, peer) if not maps[ep.name]["easy"]]
    if len(hard) == 2:
        raise RuntimeError("both NATs are destination-dependent: no direct path")
    if not hard:
        result = scenarios.punch(local, peer)
        if not result["ok"]:
            raise RuntimeError("hole punch failed")
        sids, public = result["sids"], result["mapped"]
    else:
        easy = peer if hard[0] is local else local
        result = scenarios.birthday(
            hard[0], easy, maps[hard[0].name]["public_ip"], sockets, probes, port_range
        )
        if not result["ok"]:
            raise RuntimeError(f"birthday punch failed ({result['hits']} hits)")
        sids = {hard[0].name: result["hard_sid"], easy.name: result["easy_sid"]}
        public = {hard[0].name: result["hard_public"], easy.name: result["easy_mapped"]}
        hard[0].call("close", keep=[result["hard_sid"]])
    return {"sids": sids, "public": public, "rtt_ms": result["rtt_ms"]}


def _median(values):
    return sorted(values)[len(values) // 2] if values else None


def run_flow(local, peer, path, sender, mbps, seconds, stream):
    """Send one video-like flow from ``sender`` and report how it arrived."""
    receiver = peer if sender is local else local
    sender.call(
        "flow_send", sid=path["sids"][sender.name], dest=path["public"][receiver.name],
        stream=stream, mbps=mbps, seconds=seconds,
    )
    tag, deadline = f"rtt-{stream}", time.monotonic() + seconds
    while time.monotonic() < deadline:  # RTT probes ride along with the flow
        local.call("send", sids=[path["sids"]["local"]], dests=[path["public"]["peer"]], tag=tag)
        time.sleep(max(0.0, min(2.0, deadline - time.monotonic())))
    while not sender.call("flow_status", stream=stream)["done"]:
        time.sleep(0.2)
    time.sleep(0.5)
    sent = sender.call("flow_status", stream=stream)
    got = receiver.call("flow_stats", stream=stream)
    rtts = [event["rtt_ms"] for event in _events(local, tag, kind="ack") if "rtt_ms" in event]
    row = {
        "direction": f"{sender.name}->{receiver.name}", "mbps_target": mbps,
        "seconds": seconds, "sent_packets": sent["packets"], "send_errors": sent["errors"],
        "sender_late_ms": sent["max_late_ms"],
        "rtt_ms": {"median": _median(rtts), "max": max(rtts, default=None)},
    }
    if not got:
        row.update(mbps_received=0.0, loss_pct=100.0, frames_ok_pct=0.0)
        return row
    row.update(
        mbps_received=round(got["bytes"] * 8 / seconds / 1e6, 2),
        loss_pct=round(100.0 * (1 - got["packets"] / max(1, sent["packets"])), 3),
        frames_ok_pct=round(100.0 * got["frames_complete"] / max(1, sent["frames"]), 2),
        frames_late_pct=round(100.0 * got["frames_late"] / max(1, sent["frames"]), 2),
        queue_ms=got["queue_ms"], reordered=got["reordered"],
        loss_seconds=got["loss_seconds"], worst_second_loss_pct=got["worst_second_loss_pct"],
        timeline=got["timeline"],
    )
    return row


def _show(row):
    queue = row.get("queue_ms", {})
    _say(
        f"  {row['direction']:<12} {row['mbps_target']:>5} Mbps x {row['seconds']:>3}s | "
        f"got {row['mbps_received']:>6} Mbps | loss {row['loss_pct']:>6}% | "
        f"frames ok {row['frames_ok_pct']:>6}% late {row.get('frames_late_pct', '-'):>5}% | "
        f"queue p50/p95/p99/max {queue.get('p50')}/{queue.get('p95')}/{queue.get('p99')}/"
        f"{queue.get('max')} ms | rtt med/max {row['rtt_ms']['median']}/{row['rtt_ms']['max']} ms | "
        f"lossy secs {row.get('loss_seconds')} (worst {row.get('worst_second_loss_pct')}%) | "
        f"sender late {row['sender_late_ms']} ms, errors {row['send_errors']}"
    )


def idle_lifetime(local, peer, path, gaps):
    """After each silent gap, check the path still passes packets both ways."""
    results = []
    for gap in gaps:
        time.sleep(gap)
        tag = f"idle-{gap}"
        peer.call("send", sids=[path["sids"]["peer"]], dests=[path["public"]["local"]],
                  tag=tag + "-in", repeat=3)
        time.sleep(0.8)
        inbound = bool(_events(local, tag + "-in", kind="probe"))
        local.call("send", sids=[path["sids"]["local"]], dests=[path["public"]["peer"]],
                   tag=tag + "-out", repeat=3)
        time.sleep(0.8)
        outbound = bool(_events(peer, tag + "-out", kind="probe"))
        results.append({"idle_seconds": gap, "peer_to_local": inbound, "local_to_peer": outbound})
        _say(f"  idle {gap:>3}s -> peer->local {inbound}, local->peer {outbound}")
        if not (inbound and outbound):
            break
    return results


def run(local, peer, args):
    report = {"ramp": [], "soak": None, "idle": []}
    path = connect(local, peer, args.sockets, args.probes, args.port_range)
    report["path"] = path
    _say(f"direct path: {path['public']}  rtt {path['rtt_ms']} ms")
    stream = 1
    if args.rates:
        _say("\n== ramp ==")
        for sender in (peer, local):
            for mbps in args.rates:
                report["ramp"].append(run_flow(local, peer, path, sender, mbps, args.step, stream))
                _show(report["ramp"][-1])
                stream += 1
    if args.soak_seconds:
        _say("\n== soak ==")
        sender = peer if args.soak_from == "peer" else local
        report["soak"] = run_flow(local, peer, path, sender, args.soak_mbps, args.soak_seconds, stream)
        _show(report["soak"])
    if args.idle:
        _say("\n== idle lifetime ==")
        report["idle"] = idle_lifetime(local, peer, path, args.idle)
    return report
