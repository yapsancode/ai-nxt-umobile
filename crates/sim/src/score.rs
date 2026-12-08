//! The one scoring function behind every comparison of responses: the live what-if, the owner
//! planner and the evaluation all rank options with this. Lower is better, in "seconds of walkway
//! blocking": the walkway, the wait and above all customers who walk out; staff are charged by
//! staff-minutes added; a crowded entrance is the brief's trap.

pub const WAIT_WEIGHT: f64 = 0.5;
pub const WALK_OUT_WEIGHT: f64 = 25.0;
pub const STAFF_MINUTE_WEIGHT: f64 = 2.0;
pub const ENTRANCE_PENALTY: f64 = 120.0;

pub fn score(blocked_s: f64, avg_wait_s: f64, gave_up: f64, staff_min_added: f64, entrance_crowded: bool) -> f64 {
    blocked_s
        + WAIT_WEIGHT * avg_wait_s
        + WALK_OUT_WEIGHT * gave_up
        + STAFF_MINUTE_WEIGHT * staff_min_added
        + if entrance_crowded { ENTRANCE_PENALTY } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_outs_weigh_more_than_waiting_and_staff_cost_something() {
        assert!(score(0.0, 0.0, 1.0, 0.0, false) > score(0.0, 20.0, 0.0, 0.0, false));
        assert!(score(0.0, 0.0, 0.0, 10.0, false) > 0.0);
        assert!((score(60.0, 40.0, 2.0, 3.0, true) - (60.0 + 20.0 + 50.0 + 6.0 + 120.0)).abs() < 1e-9);
    }
}
