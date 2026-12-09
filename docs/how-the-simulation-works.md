# How the simulation works

One page for judges. Everything is in metres and seconds; every random choice uses a seeded RNG,
so the same question with the same inputs gives the same numbers.

## The floor

A floor plan is walls, doors, shelves, zones and service points in **metres** (never pixels). The
simulator walks a 0.25 m navigation grid; people take the shortest walkable route around fixtures.
Each person has a goal (browse, join a line, leave). Positions are checked against a maximum step
per tick, so people cannot teleport or overlap.

## Walking: collision-free speed model

People slow down when someone is close in front and step sideways around others; they jam at a
narrow passage. This is the **collision-free speed model (CSM)** of Tordeux, Chraibi and Seyfried,
chosen because it stays stable at bottlenecks where a social-force model oscillates. It is
calibrated to the pedestrian fundamental diagram (speed vs density).

- D. Tordeux, M. Chraibi, A. Seyfried, *Collision-free speed model for pedestrian dynamics*,
  arXiv / Traffic and Granular Flow, 2015–2016.
- Reference implementation: JuPedSim (open source); we use our own Rust implementation.

## Crowding: Fruin levels of service

Density is people per m², smoothed over a **2 × 2 m window and 15–30 s**. A raw 0.5 m cell would
read 4 p/m² for one person, so we never grade on raw cells.

| LOS | people/m² | Flowline |
|---|---|---|
| A–B | < 0.43 | clear / watch |
| C | 0.43–0.72 | watch |
| D | 0.72–1.08 | alert |
| E | 1.08–2.15 | critical |
| F | > 2.15 | overflow |

J.J. Fruin, *Pedestrian Planning and Design*, 1971. Caveat: Fruin comes from transit commuters;
for a queue, length and delay matter more than density, which is why we also report waits and
walk-aways.

## Arrivals, service and queues

- **Arrivals** are exponential inter-arrival times around a rate in customers per minute (Poisson
  process). A time-of-day curve, rush events and tour groups change the rate over the run.
- **Service** at each checkout is a gamma-distributed time around its mean (shape 4, CV 0.5) —
  some people are quick, some take longer. Each checkout can have its own mean.
- **Lines** form in marked floor slots; a line that outgrows its slots bends along an overflow
  path, which is how it spills into the marked passage. People join the shortest open line; with
  the optional behaviour rules they can balk at a long line, switch lines, or give up after a wait.
- **Groups** arrive together and pay as one; basket size scales service time; an express lane takes
  small baskets. These are opt-in so the published evaluation numbers do not move.
- **Sanity checks**: Little's law (L = λW) and Erlang C (M/M/c, with the Allen-Cunneen correction
  for gamma service) as analytic baselines; `crates/sim/src/qtheory.rs` has the tests. Erlang C
  and the simulator agree within about 10% on simple cases.

## Not just "open another checkout"

Every response is simulated on **the same customers and the same random numbers** (common random
numbers), so Before → After is a fair comparison. Options include low-cost moves that don't need
another cashier: a bagging helper, a line-buster, sending people to self-checkout, an express lane,
borrowing staff for 10 minutes, or moving the line into an aisle. Each reports its **staff-minutes**.
The Compare fixes table ranks them against a target ("nobody waits more than 3 min, walkway blocked
at most 1 min") and highlights the cheapest option that meets it.

Speed-up factors (bagging ×0.75, line-buster ×0.8, group ×1.3, kiosk help) are **assumptions**,
kept in `crates/sim/src/engine/assumptions.rs` and labelled in the UI. They are not measured field
data.

## Space use

When asked, a run also samples every 5 s: occupancy vs capacity, dwell time, unused share of each
zone, where people walk (a 1 m visit grid), and seconds where the queue overlaps the through-route.

## Closing time

Opening hours can set a last-entry time. A short seeded look-ahead estimates when to stop letting
people join the line so everyone already in it is served by closing; after that, no new buyers join
and the line drains, reporting people turned away and overtime.

## Realism limits (say this out loud)

- No live camera is connected in the demo: all live numbers are **SCENARIO**.
- Walking, service-time and patience parameters are assumptions until calibrated from footage.
- The video pipeline can produce the same record format from a clip, but that path is a demo on a
  CC BY 4.0 MEVA clip with an **assumed** calibration, not a measured floor.
- Off-the-shelf person counting undercounts dense crowds (see `docs/vision.md`).

## Where the code lives

| Concern | File |
|---|---|
| Movement / steps | `crates/sim/src/engine/movement.rs` |
| Arrivals, crowd cap | `crates/sim/src/engine/arrivals.rs` |
| Lines, jockeying, giving up | `crates/sim/src/engine/lines.rs` |
| Service points, service times | `crates/sim/src/engine/service.rs` |
| Behaviour presets / baskets | `crates/sim/src/engine/behaviour.rs` |
| Low-cost moves + staff cost | `crates/sim/src/engine/moves.rs` |
| Opening hours + cut-off | `crates/sim/src/engine/hours.rs` |
| Space-use metrics | `crates/sim/src/engine/space_use.rs` |
| Density / LOS / forecast | `crates/sim/src/engine/measures.rs`, `alerts.rs` |
| Queuing theory baseline | `crates/sim/src/qtheory.rs` |
| Plan / Before-After | `crates/sim/src/plan/` |
| Seeded evaluation | `crates/sim/src/eval.rs`, `docs/specs/eval-baseline-w0.txt` |
