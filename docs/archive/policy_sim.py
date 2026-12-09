"""Toy policy comparison: how should a shop handle a lunch-time checkout queue?

Reproduces docs/ai-vs-traditional.html and docs/cost-comparison.html.
Run:  python tools/policy_sim.py   (writes docs/policy-sim-results.json)

Model (all assumptions, not measurements):
- 11:00-14:00. Arrivals to checkout per minute: base 3, lunch rush 10.5 (min 50-75), tail 7.5 (75-95), bus burst 9 (130-140).
- Each lane serves one customer in exp(mean 10 s) -> 6/min, as on the organisers' page.
- Barrier lane holds 8 people; more than that spills into the passage (0.6 m2 each).
- Staff need 90 s to open a lane; an opened lane stays open at least 5 min.
- If more than 14 are waiting, 25% of new arrivals give up.
"""
import json
import random
import statistics as st
from pathlib import Path

SERVICE_MEAN = 10.0
BARRIER_CAP = 8
RESPONSE = 90
HOLD = 300
DAY = 3 * 3600


def rate(t):
    m = t / 60
    if 50 <= m < 75:
        return 10.5
    if 75 <= m < 95:
        return 7.5
    if 130 <= m < 140:
        return 9.0
    return 3.0


def run(policy, seed):
    rng = random.Random(seed)
    t, arr = 0.0, []
    while t < DAY:
        t += rng.expovariate(11 / 60)
        if rng.random() < rate(t) / 11:
            arr.append(t)
    lanes, pending, servers, q = policy["start"], [], [0.0] * 3, []
    ai, waits, hist = 0, [], []
    blocked = staff = enc = busy = 0.0
    abandon, tt = 0, 0.0
    while tt < DAY + 3600 and (tt < DAY or q):
        while ai < len(arr) and arr[ai] <= tt:
            if len(q) > 14 and rng.random() < 0.25:
                abandon += 1
            else:
                q.append(arr[ai])
            hist.append(arr[ai])
            ai += 1
        for p in list(pending):
            if p[0] <= tt:
                lanes = p[1]
                pending.remove(p)
        for i in range(lanes):
            if servers[i] <= tt and q:
                a = q.pop(0)
                waits.append(tt - a)
                s = rng.expovariate(1 / SERVICE_MEAN)
                servers[i] = tt + s
                busy += s
        if len(q) > BARRIER_CAP:
            blocked += 1
            enc += (len(q) - BARRIER_CAP) * 0.6
        staff += lanes
        if int(tt) % 5 == 0 and tt < DAY:
            tgt = policy["decide"](tt, len(q), lanes, hist)
            cur = pending[-1][1] if pending else lanes
            if tgt != cur:
                pending.append((tt + (RESPONSE if tgt > lanes else 0), tgt))
        tt += 1
    return dict(blocked=blocked / 60, wait=st.mean(waits), staff=staff / 3600, abandon=abandon,
                enc=enc / 60, util=busy / staff, served=len(waits))


def static(n):
    return dict(start=n, decide=lambda t, ql, lo, h: n)


def reactive(hi=8, low=2):
    def d(t, ql, lo, h):
        if ql > hi:
            return min(3, lo + 1)
        if ql < low and lo > 1:
            return lo - 1
        return lo
    return dict(start=1, decide=d)


def predictive():
    def d(t, ql, lo, h):
        lam = len([x for x in h if x > t - 120]) / 2.0
        for lanes in (1, 2, 3):
            cap = lanes * 6.0
            if ql + (lam - cap) * 3.0 <= BARRIER_CAP * 0.75 and ql + (lam - cap) * 1.5 <= BARRIER_CAP:
                return lanes
        return 3
    return dict(start=1, decide=d)


def with_hold(p):
    state = {"opened_at": -1e9}
    inner = p["decide"]

    def d(t, ql, lo, h):
        tgt = inner(t, ql, lo, h)
        if tgt > lo:
            state["opened_at"] = t + RESPONSE
        if tgt < lo and t - state["opened_at"] < HOLD:
            return lo
        return tgt
    return dict(start=p["start"], decide=d)


MAKERS = {
    "Do nothing (1 lane)": lambda: static(1),
    "Always split into 2 lanes": lambda: static(2),
    "Always split into 3 lanes": lambda: static(3),
    "Rule: open a lane when queue > 8": lambda: with_hold(reactive()),
    "Smart: forecast 3 min ahead": lambda: with_hold(predictive()),
}

if __name__ == "__main__":
    out = {}
    for name, mk in MAKERS.items():
        rs = [run(mk(), s) for s in range(40)]
        out[name] = {k: round(st.mean(r[k] for r in rs), 3) for k in rs[0]}
        print(f"{name:36s}", out[name])
    path = Path(__file__).resolve().parent.parent / "docs" / "policy-sim-results.json"
    path.write_text(json.dumps(out, indent=2))
    print("wrote", path)
