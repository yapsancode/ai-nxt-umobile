//! The team roster: who is on shift, where they are, what they are doing, and who is offline.
//!
//! A member is created when a staff device joins the room (or when the manager types the shift's
//! names). Presence comes from the auth sessions: no stream and no request for 30 s = offline, and
//! the task they held goes back to unassigned. In open (local) mode there are no sessions, so
//! members the manager typed stay `free` and the manager acts on their behalf.

use crate::auth::{Role, iso_now};
use crate::state::{Inner, Task, TaskState, TaskStatus};
use serde::Serialize;
use space::{Space, ZoneKind};

/// Most people on one shift roster.
pub const MAX_MEMBERS: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberStatus {
    Free,
    OnTask,
    Offline,
}

/// A named spot on the floor, in metres (what \"I'm at ...\" offers and what a task pin shows).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    pub label: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TeamMember {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub status: MemberStatus,
    pub location: Option<Place>,
    pub task_id: Option<u32>,
    /// When the current task was given to this person (ISO-8601 UTC).
    pub task_since: Option<String>,
    /// When this person's device was last heard from (ISO-8601 UTC); null before they ever joined.
    pub last_seen: Option<String>,
    #[serde(skip)]
    pub token: Option<String>,
}

#[derive(Default)]
pub struct Roster {
    members: Vec<TeamMember>,
    next_id: u32,
}

/// Plain-words name: no control characters, trimmed, at most 24 characters.
pub fn clean_name(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(24)
        .collect()
}

/// A free-text reason: no control characters, trimmed, at most 120 characters.
pub fn clean_name_long(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect()
}

impl Roster {
    pub fn members(&self) -> &[TeamMember] {
        &self.members
    }

    pub fn get(&self, id: &str) -> Option<&TeamMember> {
        self.members.iter().find(|m| m.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut TeamMember> {
        self.members.iter_mut().find(|m| m.id == id)
    }

    pub fn by_token(&self, token: &str) -> Option<&TeamMember> {
        self.members.iter().find(|m| m.token.as_deref() == Some(token))
    }

    fn add(&mut self, name: &str, token: Option<&str>) -> Option<&mut TeamMember> {
        if self.members.len() >= MAX_MEMBERS {
            return None;
        }
        self.next_id += 1;
        self.members.push(TeamMember {
            id: format!("m{}", self.next_id),
            name: name.to_string(),
            role: Role::Staff,
            status: MemberStatus::Offline,
            location: None,
            task_id: None,
            task_since: None,
            last_seen: None,
            token: token.map(str::to_string),
        });
        self.members.last_mut()
    }

    /// A staff device joined: claim the member with this name (typed by the manager, or from an
    /// earlier visit), else add one. Returns the member id (`None` when the roster is full).
    pub fn join(&mut self, name: &str, token: &str) -> Option<String> {
        let name = clean_name(name);
        if let Some(m) = self.members.iter_mut().find(|m| m.name.eq_ignore_ascii_case(&name)) {
            m.token = Some(token.to_string());
            m.last_seen = Some(iso_now());
            if m.status == MemberStatus::Offline {
                m.status = MemberStatus::Free;
            }
            return Some(m.id.clone());
        }
        let m = self.add(&name, Some(token))?;
        m.status = MemberStatus::Free;
        m.last_seen = Some(iso_now());
        Some(m.id.clone())
    }

    /// The shift list: add the names that are missing. Members nobody is signed in as and who hold
    /// no task are dropped when their name is not on the list. Returns false if some name did not
    /// fit (the roster is full).
    pub fn set_names(&mut self, names: &[String], open_mode: bool) -> bool {
        let wanted: Vec<String> = names.iter().map(|n| clean_name(n)).filter(|n| !n.is_empty()).collect();
        self.members.retain(|m| {
            m.token.is_some() || m.task_id.is_some() || wanted.iter().any(|n| n.eq_ignore_ascii_case(&m.name))
        });
        let mut all_fit = true;
        for n in wanted {
            if !self.members.iter().any(|m| m.name.eq_ignore_ascii_case(&n)) {
                match self.add(&n, None) {
                    // with no room there are no devices: the manager's list is the whole team
                    Some(m) if open_mode => m.status = MemberStatus::Free,
                    Some(_) => {}
                    None => all_fit = false,
                }
            }
        }
        all_fit
    }

    pub fn remove(&mut self, id: &str) -> Option<TeamMember> {
        let i = self.members.iter().position(|m| m.id == id)?;
        Some(self.members.remove(i))
    }

    /// Everybody's task link goes (the story was reset).
    pub fn clear_tasks(&mut self) {
        for m in &mut self.members {
            m.task_id = None;
            m.task_since = None;
            if m.status == MemberStatus::OnTask {
                m.status = MemberStatus::Free;
            }
        }
    }

    /// Free members, nearest first to (x, y); people with no known location come last, by id.
    pub fn ranked(&self, x: f64, y: f64) -> Vec<(&TeamMember, Option<f64>)> {
        let mut v: Vec<(&TeamMember, Option<f64>)> = self
            .members
            .iter()
            .filter(|m| m.status == MemberStatus::Free)
            .map(|m| (m, m.location.as_ref().map(|l| (l.x - x).hypot(l.y - y))))
            .collect();
        v.sort_by(|a, b| match (a.1, b.1) {
            (Some(p), Some(q)) => p.total_cmp(&q).then(a.0.id.cmp(&b.0.id)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.0.id.cmp(&b.0.id),
        });
        v
    }
}

/// Give every open task of this member back to everyone (unassigned, waiting to be accepted).
/// Returns true if there was one.
pub fn release_tasks(inner: &mut Inner, member_id: &str) -> bool {
    let mut any = false;
    for t in inner
        .tasks
        .iter_mut()
        .filter(|t| t.assignee.as_deref() == Some(member_id) && is_open(t))
    {
        t.assignee = None;
        t.assignee_name = None;
        t.state = TaskState::Sent;
        t.status = TaskStatus::Sent;
        t.ack = None;
        t.ack_by = None;
        any = true;
    }
    any
}

/// Is the task still open (given to someone and not finished)?
fn is_open(t: &Task) -> bool {
    matches!(t.state, TaskState::Sent | TaskState::Accepted | TaskState::OnWay)
}

/// Apply who is online now. `online` is asked per session token; `idle_s` gives seconds since the
/// device was last heard from. Anyone who just dropped goes `offline` and their open task returns to
/// unassigned (with a log line); anyone who is back becomes `free` again.
pub fn sweep(inner: &mut Inner, open_mode: bool, online: impl Fn(&str) -> bool, idle_s: impl Fn(&str) -> Option<u64>) {
    let mut logs: Vec<(&'static str, String)> = Vec::new();
    for mi in 0..inner.roster.members.len() {
        let (token, status, id, name) = {
            let m = &inner.roster.members[mi];
            (m.token.clone(), m.status, m.id.clone(), m.name.clone())
        };
        let Some(token) = token else {
            continue; // typed by the manager and not signed in: keeps its status
        };
        let on = online(&token);
        if let Some(s) = idle_s(&token) {
            inner.roster.members[mi].last_seen = Some(crate::auth::iso_ago(s));
        }
        if open_mode {
            continue;
        }
        if !on && status != MemberStatus::Offline {
            let back = release_tasks(inner, &id);
            let m = &mut inner.roster.members[mi];
            m.status = MemberStatus::Offline;
            m.task_id = None;
            m.task_since = None;
            let text = if back {
                format!("{name} went offline; task back to unassigned")
            } else {
                format!("{name} went offline")
            };
            logs.push(("team", text));
        } else if on && status == MemberStatus::Offline {
            inner.roster.members[mi].status = MemberStatus::Free;
            logs.push(("team", format!("{name} is back online")));
        }
    }
    for (kind, text) in logs {
        inner.log(kind, text);
    }
}

// ---------------------------------------------------------------- places and pins

/// Named spots of the site: every checkout and every zone (centre), in metres.
pub fn places(space: &Space) -> Vec<Place> {
    let mut v: Vec<Place> = space
        .checkouts()
        .into_iter()
        .map(|c| Place {
            label: c.label,
            x: round1(c.pos[0]),
            y: round1(c.pos[1]),
        })
        .collect();
    for z in &space.zones {
        let (x0, y0, x1, y1) = space::bbox(&z.poly);
        v.push(Place {
            label: z.label.clone(),
            x: round1((x0 + x1) / 2.0),
            y: round1((y0 + y1) / 2.0),
        });
    }
    v
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Where on the floor a response happens (the pin on the task card).
pub fn pin_for(space: &Space, action: proto::WhatIfId) -> Place {
    use proto::WhatIfId::*;
    let all = space.checkouts();
    let staffed: Vec<_> = all.iter().filter(|c| c.kind == space::LaneKind::Staffed).collect();
    let pick = |i: usize| staffed.get(i).copied().or(staffed.first().copied()).or(all.first());
    let walkway = || {
        space.first_zone(ZoneKind::Passage).map(|z| {
            let (x0, y0, x1, y1) = space::bbox(&z.poly);
            Place {
                label: z.label.clone(),
                x: round1((x0 + x1) / 2.0),
                y: round1((y0 + y1) / 2.0),
            }
        })
    };
    let at_checkout = |i: usize| {
        pick(i).map(|c| Place {
            label: c.label.clone(),
            x: round1(c.pos[0]),
            y: round1(c.pos[1]),
        })
    };
    let found = match action {
        // the dispatch replaces this with the checkout the quiet-time advice names
        OpenLane2 | CloseLane => at_checkout(1),
        FoldLine | SingleLine | DoNothing => at_checkout(0),
        Reroute => walkway().or_else(|| at_checkout(0)),
    };
    found.unwrap_or(Place {
        label: "Floor".into(),
        x: space.width_m / 2.0,
        y: space.depth_m / 2.0,
    })
}

/// A named place for the label (case-insensitive), or the nearest named place to (x, y) within 3 m
/// as its label, else the coordinates in words.
pub fn place_at(space: &Space, label: Option<&str>, xy: Option<(f64, f64)>) -> Result<Place, String> {
    let all = places(space);
    if let Some((x, y)) = xy {
        if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 || x > space.width_m || y > space.depth_m {
            return Err(format!(
                "x and y must be inside the floor (0 to {:.0} m across, 0 to {:.0} m deep)",
                space.width_m, space.depth_m
            ));
        }
        let near = all
            .iter()
            .map(|p| (p, (p.x - x).hypot(p.y - y)))
            .filter(|(_, d)| *d <= 3.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| p.label.clone());
        let label = label
            .map(clean_name)
            .filter(|l| !l.is_empty())
            .or(near)
            .unwrap_or_else(|| format!("{x:.1} m, {y:.1} m"));
        return Ok(Place {
            label,
            x: round1(x),
            y: round1(y),
        });
    }
    let want = label.map(str::trim).unwrap_or_default();
    all.into_iter()
        .find(|p| p.label.eq_ignore_ascii_case(want))
        .ok_or_else(|| "give a place name from /api/team/places, or x and y in metres".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(r: &mut Roster, name: &str, tok: &str, at: Option<(f64, f64)>) -> String {
        let id = r.join(name, tok).unwrap();
        r.get_mut(&id).unwrap().location = at.map(|(x, y)| Place {
            label: "x".into(),
            x,
            y,
        });
        id
    }

    #[test]
    fn join_claims_a_typed_name_once() {
        let mut r = Roster::default();
        assert!(r.set_names(&["Aisha".into(), "  Bo ".into(), "aisha".into()], false));
        assert_eq!(r.members().len(), 2);
        assert!(r.members().iter().all(|m| m.status == MemberStatus::Offline));
        let id = r.join("AISHA", "tok1").unwrap();
        assert_eq!(r.members().len(), 2, "claimed, not duplicated");
        assert_eq!(r.get(&id).unwrap().status, MemberStatus::Free);
        // a name nobody is signed in as and nobody holds a task for is dropped from the shift
        assert!(r.set_names(&["Aisha".into()], false));
        assert_eq!(r.members().len(), 1);
    }

    #[test]
    fn nearest_free_member_wins_and_unlocated_come_last() {
        let mut r = Roster::default();
        let far = member(&mut r, "Far", "a", Some((10.0, 0.0)));
        let near = member(&mut r, "Near", "b", Some((2.0, 1.0)));
        let blind = member(&mut r, "Blind", "c", None);
        let busy = member(&mut r, "Busy", "d", Some((1.0, 1.0)));
        r.get_mut(&busy).unwrap().status = MemberStatus::OnTask;
        let order: Vec<&str> = r.ranked(1.0, 1.0).iter().map(|(m, _)| m.id.as_str()).collect();
        assert_eq!(order, [near.as_str(), far.as_str(), blind.as_str()]);
        let d = r.ranked(1.0, 1.0)[0].1.unwrap();
        assert!((d - 1.0f64.hypot(0.0)).abs() < 1e-9, "{d}");
    }

    #[test]
    fn places_cover_checkouts_and_zones_and_validate_xy() {
        let sp = Space::demo_concourse();
        let p = places(&sp);
        assert!(p.iter().any(|p| p.label == "Checkout 1"));
        let c1 = p.iter().find(|p| p.label == "Checkout 1").unwrap();
        let by_label = place_at(&sp, Some("checkout 1"), None).unwrap();
        assert_eq!((by_label.x, by_label.y), (c1.x, c1.y));
        let by_xy = place_at(&sp, None, Some((c1.x, c1.y))).unwrap();
        assert_eq!(by_xy.label, "Checkout 1", "snaps to a named place within 3 m");
        assert!(place_at(&sp, None, Some((-1.0, 2.0))).is_err());
        assert!(place_at(&sp, None, Some((f64::NAN, 2.0))).is_err());
        assert!(place_at(&sp, Some("the moon"), None).is_err());
        let far = place_at(&sp, None, Some((0.2, 0.2))).unwrap();
        assert!(far.label.contains(" m, "), "{}", far.label);
    }

    #[test]
    fn pin_follows_the_action() {
        let sp = Space::demo_concourse();
        let two = pin_for(&sp, proto::WhatIfId::OpenLane2);
        let one = pin_for(&sp, proto::WhatIfId::FoldLine);
        assert_eq!(two.label, "Checkout 2");
        assert_eq!(one.label, "Checkout 1");
        let r = pin_for(&sp, proto::WhatIfId::Reroute);
        assert!(r.x > 0.0 && r.y > 0.0 && !r.label.is_empty());
    }
}
