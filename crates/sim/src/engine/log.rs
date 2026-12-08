//! History log and the scheduled before/after checks.

use super::*;

impl Sim {
    pub(super) fn log(&mut self, kind: &str, text: String) {
        let (p, e) = (self.passage_grade().los, self.entrance_grade().los);
        self.history.push(HistoryEvent {
            clock: self.clock(),
            t: self.t,
            kind: kind.into(),
            text,
            passage_los: Some(p),
            entrance_los: Some(e),
        });
    }

    pub(super) fn schedule_checks(&mut self, what: &str) {
        let (p, e) = (self.passage_grade().los, self.entrance_grade().los);
        for dt in [60.0, 180.0] {
            self.checks.push((self.t + dt, what.to_string(), p, e));
        }
    }

    pub(super) fn run_checks(&mut self) {
        let due: Vec<_> = self.checks.iter().filter(|c| c.0 <= self.t).cloned().collect();
        self.checks.retain(|c| c.0 > self.t);
        for (_, what, p0, e0) in due {
            let p = self.passage_grade();
            let e = self.entrance_grade();
            let mut text = format!(
                "Check after \"{what}\": passage LOS {} ({:.2} p/m², was {}) · entrance LOS {} (was {})",
                p.los.letter(),
                p.density,
                p0.letter(),
                e.los.letter(),
                e0.letter()
            );
            if e.los > e0 && e.los >= Los::C {
                text.push_str(". Blockage has shifted toward the entrance");
            } else if p.los < Los::D && e.los < Los::D {
                text.push_str(". Passage and entrance clear");
            }
            self.log("check", text);
        }
    }
}
