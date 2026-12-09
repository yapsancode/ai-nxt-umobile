//! Service point kinds beyond the plain checkout: kiosk help and faults, food-stall pickup, booked
//! appointments at a desk.

use super::assumptions::HELPER_ASSIST_FACTOR;
use super::*;

impl Sim {
    /// Staff with the role "helper" on the floor: the ones set in the controls plus any sent by a
    /// low-cost move that is still running.
    pub fn helper_count(&self) -> u32 {
        self.controls.helpers + self.active_helpers()
    }

    /// Takes a kiosk out of service for `minutes` (an event). Whoever is at it finishes; the line
    /// moves to the other kiosks. Errors are plain sentences.
    pub fn kiosk_fault(&mut self, lane_id: &str, minutes: f64) -> Result<(), String> {
        if !minutes.is_finite() || minutes <= 0.0 {
            return Err("A fault needs a number of minutes above 0.".into());
        }
        let i = self
            .layout
            .lane_ids
            .iter()
            .position(|id| id == lane_id)
            .ok_or_else(|| format!("There is no kiosk with id \"{lane_id}\" on this floor."))?;
        if self.layout.kinds[i] != LaneKind::Kiosk {
            return Err(format!("{} is not a kiosk.", self.layout.lane_label(i)));
        }
        self.tills[i].break_until = self.t + minutes * 60.0;
        let label = self.layout.lane_label(i);
        self.log(
            "scenario",
            format!("Event: {label} is out of service for {minutes:.0} min"),
        );
        Ok(())
    }

    /// Is any self-service point working? (When every kiosk is down, nobody lines up for them.)
    pub(super) fn self_serving(&self) -> bool {
        (self.layout.n_staffed..self.tills.len()).any(|i| self.till_serving(&self.tills[i]))
    }

    /// Extra seconds the person called to checkout `i` needs for help (kiosks only). A helper at hand
    /// makes it shorter, but one helper helps one person at a time.
    pub(super) fn assist_extra(&mut self, i: usize) -> f64 {
        let Some(o) = self.layout.lane_opts.get(i) else {
            return 0.0;
        };
        if o.assist_share <= 0.0 || o.assist_extra_s <= 0.0 {
            return 0.0;
        }
        let (share, extra) = (o.assist_share, o.assist_extra_s);
        if !self.rng.chance(share) {
            return 0.0;
        }
        self.ext.assisted += 1;
        let helpers = self.helper_count() as usize;
        if helpers == 0 {
            return extra;
        }
        self.ext.helper_free.resize(helpers, 0.0);
        let k = (0..helpers)
            .min_by(|&a, &b| self.ext.helper_free[a].total_cmp(&self.ext.helper_free[b]))
            .unwrap_or(0);
        let wait = (self.ext.helper_free[k] - self.t).max(0.0);
        let dur = extra * HELPER_ASSIST_FACTOR;
        self.ext.helper_free[k] = self.t + wait + dur;
        wait + dur
    }

    /// The person `i` has just paid at checkout `k`: a food stall sends them to the pickup spot to
    /// wait. Returns true when it did (the caller then does not send them out).
    pub(super) fn start_pickup(&mut self, i: usize, k: usize) -> bool {
        let pickup = self.layout.lane_opts.get(k).map_or(0.0, |o| o.pickup_s);
        if pickup <= 0.0 {
            return false;
        }
        let lane = self.layout.lanes[k];
        let spot = self.standable([lane[0] + 1.3, lane[1]]);
        self.agents[i].goal = Goal::Pickup { spot, until: pickup };
        self.agents[i].arrived = false;
        true
    }

    /// Booked arrivals at desks (appointments, minutes from the start) turn up on time.
    pub(super) fn spawn_appointments(&mut self) {
        while let Some(&(at, lane)) = self.ext.appointments.get(self.ext.next_appointment) {
            if self.t < at {
                break;
            }
            self.ext.next_appointment += 1;
            self.try_spawn_buyer(Some(lane));
        }
    }
}
