//! Customer QR check-in (a virtual queue) and the automated line barrier.
//!
//! The camera never identifies anyone. A check-in is the only identity, it is opt-in, and a member
//! is a random id, an optional first name and visit times (never a phone number, email or photo).
//!
//! [`Checkin`] is plain data with injected clocks (no sleeping in tests). Handlers use the in-memory
//! state only; database writes are queued to one writer task (`try_send`, never awaited by a
//! request) and a failed write is logged and dropped, like the session archive.

use crate::auth::{iso_at, random_hex};
use crate::state::Shared;
use proto::Pt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::{CheckinRow, MemberRow};
use tokio::sync::{mpsc, oneshot};

/// A called customer has this long (real seconds) to come to the barrier.
pub const CALL_WINDOW_S: u64 = 180;
/// How long the barrier shows "opening" after someone enters.
pub const PULSE_S: u64 = 4;
/// Tickets waiting or called at once.
pub const MAX_ACTIVE: usize = 500;
/// Most members kept (further joins become plain check-ins).
const MAX_MEMBERS: usize = 100_000;
const QUEUE: usize = 1024;
const WARN_EVERY: Duration = Duration::from_secs(30);

/// A moment on both clocks: the monotonic one (deadlines) and the calendar one (what is shown).
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub at: Instant,
    pub unix: i64,
}

impl Stamp {
    pub fn now() -> Stamp {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Stamp {
            at: Instant::now(),
            unix,
        }
    }

    pub fn plus_s(self, s: u64) -> Stamp {
        Stamp {
            at: self.at + Duration::from_secs(s),
            unix: self.unix + s as i64,
        }
    }
}

/// Unix seconds of an RFC 3339 UTC time like `2026-12-10T01:00:00Z`.
pub fn parse_iso(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi, se) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Auto,
    Open,
    Closed,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s {
            "off" => Mode::Off,
            "auto" => Mode::Auto,
            "open" => Mode::Open,
            "closed" => Mode::Closed,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Waiting,
    Called,
    Entered,
    Left,
    Expired,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Called => "called",
            Status::Entered => "entered",
            Status::Left => "left",
            Status::Expired => "expired",
        }
    }
    fn parse(s: &str) -> Status {
        match s {
            "waiting" => Status::Waiting,
            "called" => Status::Called,
            "entered" => Status::Entered,
            "left" => Status::Left,
            _ => Status::Expired,
        }
    }
    fn active(self) -> bool {
        matches!(self, Status::Waiting | Status::Called)
    }
}

struct Member {
    id: String,
    name: Option<String>,
    joined: i64,
    visits: i64,
    last_visit: i64,
    terms: Option<String>,
}

struct Rec {
    id: i64,
    seq: u32,
    /// Empty for rows read back from the database: those can never be looked up.
    token: String,
    member_id: Option<String>,
    terms: Option<String>,
    /// The member's visit number at this check-in (1 = joined); `None` for a guest.
    visit: Option<i64>,
    /// Had to wait for the barrier (was not called at check-in).
    held: bool,
    site: String,
    status: Status,
    created: i64,
    called: Option<i64>,
    deadline: Option<Instant>,
    entered: Option<i64>,
    waited_s: Option<i64>,
}

/// What the barrier needs from the live floor; refreshed about once a second.
#[derive(Clone, Debug)]
pub struct View {
    pub site_id: String,
    pub site_name: String,
    pub lane_noun: String,
    pub in_line: u32,
    pub hold_at: u32,
    pub pos: Option<Pt>,
    pub secs_per_customer: f64,
    pub lanes_open: u32,
    pub gate_held: u32,
}

impl Default for View {
    fn default() -> View {
        View {
            site_id: String::new(),
            site_name: String::new(),
            lane_noun: "checkout".into(),
            in_line: 0,
            hold_at: 1,
            pos: None,
            secs_per_customer: 10.0,
            lanes_open: 1,
            gate_held: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Write {
    Member(MemberRow),
    Forget(String),
    Checkin(CheckinRow),
    Scans { site: String, day: String, scans: i64 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    Full,
    Unknown,
    NotYourTurn,
}

#[derive(Default)]
pub struct Request {
    pub member_id: Option<String>,
    /// `Some(name)`: become a member now (the name may be empty).
    pub join: Option<Option<String>>,
    pub terms: Option<String>,
}

pub struct Checkin {
    pub mode: Mode,
    recs: Vec<Rec>,
    members: HashMap<String, Member>,
    next_id: i64,
    pub view: View,
    pulse_until: Option<Stamp>,
    held_sim: u32,
    last_gate_held: u32,
    offset_s: i64,
    day_start: i64,
    out: Vec<Write>,
    pub stored: bool,
    /// Page opens per (site, local day).
    scans: HashMap<(String, String), u32>,
    scans_dirty: HashSet<(String, String)>,
    /// The ticket being opened right now (it is not "held" if called at once).
    fresh: Option<i64>,
}

/// Check-ins and counts are kept this many days.
const KEEP_DAYS: i64 = 30;

/// The agreed-terms version: at most 8 letters and digits, else dropped.
pub fn clean_terms(raw: &str) -> Option<String> {
    let t = raw.trim();
    (!t.is_empty() && t.chars().count() <= 8 && t.chars().all(|c| c.is_ascii_alphanumeric())).then(|| t.to_string())
}

fn day_start_of(unix: i64, offset_s: i64) -> i64 {
    (unix + offset_s).div_euclid(86_400) * 86_400 - offset_s
}

impl Checkin {
    pub fn new(offset_s: i64, now_unix: i64) -> Checkin {
        Checkin {
            mode: Mode::Off,
            recs: Vec::new(),
            members: HashMap::new(),
            next_id: 1,
            view: View::default(),
            pulse_until: None,
            held_sim: 0,
            last_gate_held: 0,
            offset_s,
            day_start: day_start_of(now_unix, offset_s),
            out: Vec::new(),
            stored: false,
            scans: HashMap::new(),
            scans_dirty: HashSet::new(),
            fresh: None,
        }
    }

    pub fn day_start(&self) -> i64 {
        self.day_start
    }

    pub fn set_offset(&mut self, offset_s: i64, now_unix: i64) {
        self.offset_s = offset_s;
        self.day_start = day_start_of(now_unix, offset_s);
    }

    /// Take what the database holds. Tickets that were still open when the server stopped can
    /// never be reached again (tokens are not stored), so they become expired.
    pub fn load(
        &mut self,
        members: Vec<MemberRow>,
        rows: Vec<CheckinRow>,
        next_id: i64,
        scans: Vec<(String, String, i64)>,
    ) {
        for (site, day, n) in scans {
            self.scans.insert((site, day), n.max(0) as u32);
        }
        let mut per_day: HashMap<i64, u32> = HashMap::new();
        for m in members {
            self.members.insert(
                m.id.clone(),
                Member {
                    joined: parse_iso(&m.joined_at).unwrap_or(0),
                    last_visit: parse_iso(&m.last_visit).unwrap_or(0),
                    id: m.id,
                    name: m.name,
                    visits: m.visits,
                    terms: m.terms,
                },
            );
        }
        self.next_id = self.next_id.max(next_id);
        for r in rows {
            let mut status = Status::parse(&r.status);
            let was_active = status.active();
            if was_active {
                status = Status::Expired;
            }
            let created = parse_iso(&r.created_at).unwrap_or(0);
            let n = per_day.entry(day_start_of(created, self.offset_s)).or_insert(0);
            *n += 1;
            let rec = Rec {
                id: r.id,
                seq: *n,
                token: String::new(),
                member_id: r.member_id,
                terms: r.terms,
                visit: r.visit,
                held: r.held,
                site: r.site,
                status,
                created,
                called: r.called_at.as_deref().and_then(parse_iso),
                deadline: None,
                entered: r.entered_at.as_deref().and_then(parse_iso),
                waited_s: r.waited_s,
            };
            if was_active {
                self.out.push(Write::Checkin(row_of(&rec)));
            }
            self.recs.push(rec);
        }
    }

    pub fn take_writes(&mut self) -> Vec<Write> {
        std::mem::take(&mut self.out)
    }

    fn count(&self, s: Status) -> usize {
        self.recs.iter().filter(|r| r.status == s).count()
    }

    pub fn waiting(&self) -> usize {
        self.count(Status::Waiting)
    }

    pub fn called(&self) -> usize {
        self.count(Status::Called)
    }

    pub fn state(&self) -> &'static str {
        match self.mode {
            Mode::Off | Mode::Open => "open",
            Mode::Closed => "closed",
            Mode::Auto => {
                if self.view.in_line < self.view.hold_at {
                    "open"
                } else {
                    "closed"
                }
            }
        }
    }

    pub fn barrier_json(&self) -> Value {
        json!({ "mode": self.mode, "state": self.state() })
    }

    /// Seconds to wait behind `people` others, from the live floor's own numbers (an estimate).
    fn est_s(&self, people: usize) -> u32 {
        let v = &self.view;
        (people as f64 * v.secs_per_customer / f64::from(v.lanes_open.max(1))).round() as u32
    }

    pub fn info_json(&self) -> Value {
        let v = &self.view;
        json!({
            "site_name": v.site_name,
            "lane_noun": v.lane_noun,
            "barrier": self.barrier_json(),
            "waiting": self.waiting(),
            "in_line": v.in_line,
            "hold_at": v.hold_at,
            "est_wait_s": self.est_s(self.waiting() + self.called() + v.in_line as usize),
            "simulated": true,
        })
    }

    /// Open a ticket. Returns its token.
    pub fn check_in(&mut self, now: Stamp, req: Request) -> Result<String, Fail> {
        if self.recs.iter().filter(|r| r.status.active()).count() >= MAX_ACTIVE {
            return Err(Fail::Full);
        }
        let mut member_id = None;
        let mut visit = None;
        let terms = req.terms;
        if let Some(name) = req.join {
            if self.members.len() < MAX_MEMBERS {
                let id = random_hex(16);
                let m = Member {
                    id: id.clone(),
                    name: name.map(|n| crate::team::clean_name(&n)).filter(|n| !n.is_empty()),
                    joined: now.unix,
                    visits: 1,
                    last_visit: now.unix,
                    terms: terms.clone(),
                };
                self.out.push(Write::Member(member_row(&m)));
                self.members.insert(id.clone(), m);
                member_id = Some(id);
                visit = Some(1);
            }
        } else if let Some(id) = req.member_id
            && let Some(m) = self.members.get_mut(&id)
        {
            m.visits += 1;
            m.last_visit = now.unix;
            self.out.push(Write::Member(member_row(m)));
            visit = Some(m.visits);
            member_id = Some(id);
        }
        let day = self.day_start;
        let seq = self
            .recs
            .iter()
            .filter(|r| r.created >= day)
            .map(|r| r.seq)
            .max()
            .unwrap_or(0)
            + 1;
        let token = random_hex(16);
        let rec = Rec {
            id: self.next_id,
            seq,
            token: token.clone(),
            member_id,
            terms,
            visit,
            held: false,
            site: self.view.site_id.clone(),
            status: Status::Waiting,
            created: now.unix,
            called: None,
            deadline: None,
            entered: None,
            waited_s: None,
        };
        self.next_id += 1;
        self.out.push(Write::Checkin(row_of(&rec)));
        self.fresh = Some(rec.id);
        self.recs.push(rec);
        self.call_pass(now);
        self.fresh = None;
        Ok(token)
    }

    fn find(&self, token: &str) -> Option<usize> {
        if token.is_empty() {
            return None;
        }
        self.recs.iter().position(|r| r.token == token)
    }

    fn set_status(&mut self, i: usize, s: Status) {
        self.recs[i].status = s;
        self.out.push(Write::Checkin(row_of(&self.recs[i])));
    }

    /// Call the oldest waiting tickets while the line has room (or at once with the barrier off).
    fn call_pass(&mut self, now: Stamp) {
        loop {
            let room = match self.mode {
                Mode::Off => true,
                Mode::Closed => false,
                Mode::Auto | Mode::Open => self.view.in_line as usize + self.called() < self.view.hold_at as usize,
            };
            if !room {
                return;
            }
            let Some(i) = self.recs.iter().position(|r| r.status == Status::Waiting) else {
                return;
            };
            self.recs[i].held = self.fresh != Some(self.recs[i].id);
            self.recs[i].called = Some(now.unix);
            self.recs[i].deadline = Some(now.at + Duration::from_secs(CALL_WINDOW_S));
            self.set_status(i, Status::Called);
        }
    }

    fn expire_due(&mut self, now: Stamp) {
        for i in 0..self.recs.len() {
            if self.recs[i].status == Status::Called && self.recs[i].deadline.is_some_and(|d| now.at >= d) {
                self.set_status(i, Status::Expired);
            }
        }
    }

    /// Once a second: new day, expired calls, then call the next tickets.
    pub fn tick(&mut self, now: Stamp) {
        let day = day_start_of(now.unix, self.offset_s);
        if day != self.day_start {
            self.day_start = day;
            for i in 0..self.recs.len() {
                if self.recs[i].status.active() {
                    self.set_status(i, Status::Expired);
                }
            }
            self.recs.retain(|r| r.created >= day - (KEEP_DAYS - 1) * 86_400);
        }
        self.expire_due(now);
        self.call_pass(now);
        self.flush_scans();
    }

    /// The customer confirmed at the barrier. The caller then adds one person to the simulated line.
    pub fn enter(&mut self, token: &str, now: Stamp) -> Result<(), Fail> {
        let i = self.find(token).ok_or(Fail::Unknown)?;
        self.expire_due(now);
        if self.recs[i].status != Status::Called {
            return Err(Fail::NotYourTurn);
        }
        self.recs[i].entered = Some(now.unix);
        self.recs[i].waited_s = Some((now.unix - self.recs[i].created).max(0));
        self.recs[i].deadline = None;
        self.set_status(i, Status::Entered);
        self.pulse_until = Some(now.plus_s(PULSE_S));
        // the person is about to stand in the line; count them before the next refresh
        self.view.in_line += 1;
        Ok(())
    }

    pub fn leave(&mut self, token: &str, now: Stamp) -> Result<(), Fail> {
        let i = self.find(token).ok_or(Fail::Unknown)?;
        if self.recs[i].status.active() {
            self.set_status(i, Status::Left);
            self.call_pass(now);
        }
        Ok(())
    }

    pub fn forget(&mut self, member_id: &str) {
        self.members.remove(member_id);
        for r in &mut self.recs {
            if r.member_id.as_deref() == Some(member_id) {
                r.member_id = None;
                r.visit = None;
            }
        }
        self.out.push(Write::Forget(member_id.to_string()));
    }

    pub fn ticket_json(&self, token: &str) -> Option<Value> {
        let i = self.find(token)?;
        let r = &self.recs[i];
        let ahead = if r.status == Status::Waiting {
            self.recs
                .iter()
                .filter(|o| o.status == Status::Waiting && o.seq < r.seq)
                .count()
        } else {
            0
        };
        let est = match r.status {
            Status::Waiting => self.est_s(ahead + self.called() + self.view.in_line as usize),
            Status::Called => self.est_s(self.view.in_line as usize),
            _ => 0,
        };
        let mut v = json!({
            "token": r.token,
            "number": number(r.seq),
            "status": r.status,
            "ahead": ahead,
            "est_wait_s": est,
            "created_at": iso_at(r.created),
            "barrier": self.barrier_json(),
        });
        let o = v.as_object_mut().expect("object");
        if let Some(c) = r.called {
            o.insert("called_at".into(), json!(iso_at(c)));
            if r.status == Status::Called {
                o.insert("enter_by".into(), json!(iso_at(c + CALL_WINDOW_S as i64)));
            }
        }
        if let Some(e) = r.entered {
            o.insert("entered_at".into(), json!(iso_at(e)));
        }
        if let Some(m) = r.member_id.as_ref().and_then(|id| self.members.get(id)) {
            let mut mj = json!({ "id": m.id, "visits": m.visits });
            if let Some(n) = &m.name {
                mj["name"] = json!(n);
            }
            o.insert("member".into(), mj);
        }
        Some(v)
    }

    /// A page open (the customer page calls this once).
    pub fn scan(&mut self) {
        let key = (self.view.site_id.clone(), self.local_date(self.day_start));
        *self.scans.entry(key.clone()).or_insert(0) += 1;
        self.scans_dirty.insert(key);
    }

    /// `YYYY-MM-DD` of the local day that starts at `day_start`.
    fn local_date(&self, day_start: i64) -> String {
        iso_at(day_start + self.offset_s)[..10].to_string()
    }

    /// Changed scan counts, as absolute values (sent about once a second).
    fn flush_scans(&mut self) {
        for key in std::mem::take(&mut self.scans_dirty) {
            let scans = i64::from(self.scans.get(&key).copied().unwrap_or(0));
            self.out.push(Write::Scans {
                site: key.0,
                day: key.1,
                scans,
            });
        }
    }

    /// The numbers behind the customer section: per day, totals, members, hours. All from stored
    /// rows, zero-filled, no money.
    pub fn insights_json(&self, days: usize) -> Value {
        let days = days.clamp(1, 30);
        let first = self.day_start - (days as i64 - 1) * 86_400;
        #[derive(Default, Clone)]
        struct D {
            checkins: u32,
            entered: u32,
            new_members: u32,
            returning: u32,
        }
        let mut per = vec![D::default(); days];
        let mut hours = [(0u32, 0u32); 24];
        let (mut left, mut kept) = (0u32, 0u32);
        let mut waits: Vec<i64> = vec![];
        for r in self.recs.iter().filter(|r| r.created >= first) {
            let i =
                (((r.created + self.offset_s).div_euclid(86_400) * 86_400 - self.offset_s - first) / 86_400) as usize;
            let Some(d) = per.get_mut(i) else { continue };
            d.checkins += 1;
            let h = ((r.created + self.offset_s).rem_euclid(86_400) / 3600) as usize;
            hours[h].0 += 1;
            match r.visit {
                Some(1) => d.new_members += 1,
                Some(v) if v >= 2 => {
                    d.returning += 1;
                    hours[h].1 += 1;
                }
                _ => {}
            }
            match r.status {
                Status::Entered => {
                    d.entered += 1;
                    waits.extend(r.waited_s);
                    if r.held {
                        kept += 1;
                    }
                }
                Status::Left | Status::Expired => left += 1,
                _ => {}
            }
        }
        let day_rows: Vec<Value> = per
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let date = self.local_date(first + i as i64 * 86_400);
                let scans: u32 = self
                    .scans
                    .iter()
                    .filter(|((_, day), _)| *day == date)
                    .map(|(_, n)| *n)
                    .sum();
                json!({ "date": date, "scans": scans, "checkins": d.checkins, "entered": d.entered,
                        "new_members": d.new_members, "returning": d.returning })
            })
            .collect();
        let sum = |k: &str| day_rows.iter().map(|d| d[k].as_u64().unwrap_or(0)).sum::<u64>();
        let best = hours.iter().map(|h| h.0).max().unwrap_or(0);
        let busiest = (best > 0).then(|| hours.iter().position(|h| h.0 == best)).flatten();
        let visits: Vec<i64> = self.members.values().map(|m| m.visits).collect();
        let avg_visits = if visits.is_empty() {
            0.0
        } else {
            (visits.iter().sum::<i64>() as f64 / visits.len() as f64 * 10.0).round() / 10.0
        };
        let avg_wait = if waits.is_empty() {
            0
        } else {
            (waits.iter().sum::<i64>() as f64 / waits.len() as f64).round() as i64
        };
        json!({
            "stored": if self.stored { "sqlite" } else { "memory" },
            "days": day_rows,
            "totals": {
                "scans": sum("scans"), "checkins": sum("checkins"), "entered": sum("entered"),
                "new_members": sum("new_members"), "returning": sum("returning"), "left_or_expired": left,
            },
            "members": {
                "total": visits.len(),
                "returning": visits.iter().filter(|&&v| v >= 2).count(),
                "avg_visits": avg_visits,
            },
            "by_hour": hours.iter().enumerate()
                .map(|(h, (c, r))| json!({ "hour": h, "checkins": c, "returning": r }))
                .collect::<Vec<_>>(),
            "busiest_hour": busiest,
            "avg_wait_s": avg_wait,
            "kept": kept,
        })
    }

    /// Fold the live floor's numbers in and count what the barrier held back.
    pub fn refresh(&mut self, view: View) {
        let g = view.gate_held;
        self.held_sim += if g >= self.last_gate_held {
            g - self.last_gate_held
        } else {
            g
        };
        self.last_gate_held = g;
        self.view = view;
    }

    /// Switch the barrier. Counting held people starts again when it is switched on.
    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode == Mode::Off && mode != Mode::Off {
            self.held_sim = 0;
        }
        self.mode = mode;
    }

    /// The hold the simulated floor should apply (`None` = no barrier).
    pub fn gate_hold(&self) -> Option<u32> {
        match self.mode {
            Mode::Auto => Some(self.view.hold_at),
            Mode::Closed => Some(0),
            Mode::Off | Mode::Open => None,
        }
    }

    pub fn supervisor_json(&self, now: Stamp) -> Value {
        let today: Vec<&Rec> = self.recs.iter().filter(|r| r.created >= self.day_start).collect();
        let entered: Vec<&&Rec> = today.iter().filter(|r| r.status == Status::Entered).collect();
        let waits: Vec<i64> = entered.iter().filter_map(|r| r.waited_s).collect();
        let avg = if waits.is_empty() {
            0
        } else {
            (waits.iter().sum::<i64>() as f64 / waits.len() as f64).round() as i64
        };
        let joining = today.iter().filter(|r| r.visit == Some(1)).count();
        let returning = today.iter().filter(|r| r.visit.is_some_and(|v| v >= 2)).count();
        let mut by_hour = [(0u32, 0u32); 24];
        for r in &today {
            let h = ((r.created + self.offset_s).rem_euclid(86_400) / 3600) as usize;
            by_hour[h].0 += 1;
            if r.visit == Some(1) {
                by_hour[h].1 += 1;
            }
        }
        let mut v = json!({
            "mode": self.mode,
            "state": self.state(),
            "hold_at": self.view.hold_at,
            "in_line": self.view.in_line,
            "waiting": self.waiting(),
            "called": self.called(),
            "pos": self.view.pos,
            "held_sim": self.held_sim,
            "today": {
                "checkins": today.len(),
                "entered": entered.len(),
                "left_or_expired": today.iter().filter(|r| matches!(r.status, Status::Left | Status::Expired)).count(),
                "members": joining,
                "returning": returning,
                "avg_wait_s": avg,
                "terms_accepted": today.iter().filter(|r| r.terms.is_some()).count(),
            },
            "by_hour": by_hour.iter().enumerate()
                .map(|(h, (c, m))| json!({ "hour": h, "checkins": c, "members": m }))
                .collect::<Vec<_>>(),
            "stored": if self.stored { "sqlite" } else { "memory" },
            "checkin_path": "/#/checkin",
        });
        if let Some(p) = self.pulse_until.filter(|p| p.at > now.at) {
            v["pulse_until"] = json!(iso_at(p.unix));
        }
        v
    }

    /// What the supervisor may see of the stored rows: newest first, short ids, no tokens.
    pub fn records_json(&self, limit: usize) -> Value {
        let mut members: Vec<&Member> = self.members.values().collect();
        members.sort_by(|a, b| b.joined.cmp(&a.joined).then(a.id.cmp(&b.id)));
        let members: Vec<Value> = members
            .iter()
            .take(limit)
            .map(|m| {
                let mut o = json!({
                    "id_short": format!("{}\u{2026}", m.id.chars().take(6).collect::<String>()),
                    "joined_at": iso_at(m.joined),
                    "visits": m.visits,
                    "last_visit": iso_at(m.last_visit),
                });
                if let Some(n) = &m.name {
                    o["name"] = json!(n);
                }
                if let Some(t) = &m.terms {
                    o["terms"] = json!(t);
                }
                o
            })
            .collect();
        let checkins: Vec<Value> = self
            .recs
            .iter()
            .rev()
            .take(limit)
            .map(|r| {
                let mut o = json!({
                    "number": number(r.seq),
                    "status": r.status,
                    "member": r.member_id.is_some(),
                    "created_at": iso_at(r.created),
                });
                if let Some(c) = r.called {
                    o["called_at"] = json!(iso_at(c));
                }
                if let Some(e) = r.entered {
                    o["entered_at"] = json!(iso_at(e));
                }
                if let Some(w) = r.waited_s {
                    o["waited_s"] = json!(w);
                }
                if let Some(t) = &r.terms {
                    o["terms"] = json!(t);
                }
                o
            })
            .collect();
        json!({
            "stored": if self.stored { "sqlite" } else { "memory" },
            "totals": { "members": self.members.len(), "checkins": self.recs.len() },
            "members": members,
            "checkins": checkins,
        })
    }

    #[cfg(test)]
    pub fn member_visits(&self, id: &str) -> Option<i64> {
        self.members.get(id).map(|m| m.visits)
    }

    #[cfg(test)]
    pub fn member_count(&self) -> usize {
        self.members.len()
    }
}

pub fn number(seq: u32) -> String {
    format!("A-{seq:03}")
}

fn member_row(m: &Member) -> MemberRow {
    MemberRow {
        id: m.id.clone(),
        name: m.name.clone(),
        joined_at: iso_at(m.joined),
        visits: m.visits,
        last_visit: iso_at(m.last_visit),
        terms: m.terms.clone(),
    }
}

fn row_of(r: &Rec) -> CheckinRow {
    CheckinRow {
        id: r.id,
        site: r.site.clone(),
        member_id: r.member_id.clone(),
        created_at: iso_at(r.created),
        called_at: r.called.map(iso_at),
        entered_at: r.entered.map(iso_at),
        status: r.status.as_str().into(),
        waited_s: r.waited_s,
        terms: r.terms.clone(),
        visit: r.visit,
        held: r.held,
    }
}

enum Msg {
    Write(Box<Write>),
    #[cfg_attr(not(test), allow(dead_code))]
    Flush(oneshot::Sender<()>),
}

/// The queue to the database writer; lives on `AppState` once the database is attached.
pub struct DbSink {
    tx: mpsc::Sender<Msg>,
    pub db: Arc<store::Archive>,
    dropped: AtomicU64,
    #[cfg_attr(not(test), allow(dead_code))]
    errors: Arc<AtomicU64>,
}

impl DbSink {
    fn start(db: Arc<store::Archive>) -> DbSink {
        let (tx, mut rx) = mpsc::channel::<Msg>(QUEUE);
        let errors = Arc::new(AtomicU64::new(0));
        let (d, e) = (db.clone(), errors.clone());
        tokio::spawn(async move {
            let mut warned: Option<Instant> = None;
            while let Some(msg) = rx.recv().await {
                let res = match msg {
                    Msg::Write(w) => match *w {
                        Write::Member(m) => d.member_upsert(&m).await,
                        Write::Forget(id) => d.member_forget(&id).await,
                        Write::Checkin(c) => d.checkin_upsert(&c).await,
                        Write::Scans { site, day, scans } => d.scans_set(&site, &day, scans).await,
                    },
                    Msg::Flush(done) => {
                        let _ = done.send(());
                        Ok(())
                    }
                };
                if let Err(err) = res {
                    e.fetch_add(1, Ordering::Relaxed);
                    if warned.is_none_or(|t| t.elapsed() >= WARN_EVERY) {
                        warned = Some(Instant::now());
                        tracing::warn!("check-in database write failed (kept in memory only): {err}");
                    }
                }
            }
        });
        DbSink {
            tx,
            db,
            dropped: AtomicU64::new(0),
            errors,
        }
    }

    fn send(&self, w: Write) {
        if self.tx.try_send(Msg::Write(Box::new(w))).is_err() {
            let n = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            if n == 1 || n.is_multiple_of(100) {
                tracing::warn!("check-in writer is behind: {n} writes dropped so far");
            }
        }
    }

    #[cfg(test)]
    pub async fn flush(&self) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Msg::Flush(done)).await.is_ok() {
            let _ = wait.await;
        }
    }

    #[cfg(test)]
    pub fn write_errors(&self) -> u64 {
        self.errors.load(Ordering::Relaxed)
    }
}

impl crate::state::AppState {
    pub fn checkin(&self) -> std::sync::MutexGuard<'_, Checkin> {
        self.checkin.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn checkin_send(&self, writes: Vec<Write>) {
        if let Some(sink) = self.checkin_db.get() {
            writes.into_iter().for_each(|w| sink.send(w));
        }
    }

    /// Run `f` on the check-in state, then queue the database writes it produced.
    pub fn with_checkin<T>(&self, f: impl FnOnce(&mut Checkin) -> T) -> T {
        let (out, writes) = {
            let mut c = self.checkin();
            let out = f(&mut c);
            (out, c.take_writes())
        };
        self.checkin_send(writes);
        out
    }

    /// Read the live floor (never while holding the check-in lock) and apply the barrier to it.
    pub fn checkin_refresh(&self) {
        let hold = self.checkin().gate_hold();
        let view = {
            let mut inner = self.lock();
            inner.sim.set_gate_hold(hold);
            let g = inner.sim.gate_view();
            View {
                site_id: inner.sim.site_id().to_string(),
                site_name: inner.sim.space.name.clone(),
                lane_noun: inner.sim.layout.lane_noun().to_string(),
                in_line: g.in_line,
                hold_at: g.hold_at,
                pos: g.pos,
                secs_per_customer: g.secs_per_customer,
                lanes_open: g.lanes_open,
                gate_held: inner.sim.gate_held(),
            }
        };
        self.checkin().refresh(view);
    }

    /// The once-a-second pass with an injected clock.
    pub fn checkin_tick_at(&self, now: Stamp) {
        self.checkin_refresh();
        self.with_checkin(|c| c.tick(now));
    }

    /// One checked-in customer joins the back of the line on the live floor.
    pub fn checkin_enter_floor(&self) {
        self.lock().sim.join_line_now();
    }

    /// Open the check-in tables in the session archive (when there is one) and read them back.
    /// A failure is logged and the check-in runs from memory.
    pub async fn checkin_attach(&self) {
        let Some(db) = self.archive_db() else { return };
        let since = iso_at(self.checkin().day_start() - (KEEP_DAYS - 1) * 86_400);
        let since_day = since[..10].to_string();
        let loaded = match db.checkin_load(&since).await {
            Ok(l) => db.scans_load(&since_day).await.map(|s| (l, s)),
            Err(e) => Err(e),
        };
        match loaded {
            Ok(((members, rows, next), scans)) => {
                let _ = self.checkin_db.set(DbSink::start(db));
                self.with_checkin(|c| {
                    c.load(members, rows, next, scans);
                    c.stored = true;
                });
            }
            Err(e) => tracing::warn!("check-in database unusable, running from memory: {e}"),
        }
    }

    /// Total check-ins in the database (30 days), when there is one.
    pub async fn checkin_db_total(&self) -> Option<u64> {
        self.checkin_db.get()?.db.checkin_count().await.ok()
    }

    #[cfg(test)]
    pub async fn checkin_flush(&self) {
        if let Some(s) = self.checkin_db.get() {
            s.flush().await;
        }
    }

    #[cfg(test)]
    pub fn checkin_write_errors(&self) -> u64 {
        self.checkin_db.get().map_or(0, DbSink::write_errors)
    }
}

/// The background pass: about once a second.
pub async fn run_checkin_loop(state: Shared) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        state.checkin_tick_at(Stamp::now());
    }
}

#[cfg(test)]
mod tests;
