-- Customer check-in (opt-in membership). No phone, email or photo is ever stored.
CREATE TABLE IF NOT EXISTS members (
    id TEXT PRIMARY KEY,
    name TEXT NULL,
    joined_at TEXT NOT NULL,
    visits INTEGER NOT NULL,
    last_visit TEXT NOT NULL,
    terms TEXT NULL
);
CREATE TABLE IF NOT EXISTS checkins (
    id INTEGER PRIMARY KEY,
    site TEXT NOT NULL,
    member_id TEXT NULL,
    created_at TEXT NOT NULL,
    called_at TEXT NULL,
    entered_at TEXT NULL,
    status TEXT NOT NULL,
    waited_s INTEGER NULL,
    terms TEXT NULL,
    visit INTEGER NULL,
    held INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS checkins_created ON checkins(created_at);
-- Page opens per local day (a count, nothing about who).
CREATE TABLE IF NOT EXISTS checkin_days (
    site TEXT NOT NULL,
    day TEXT NOT NULL,
    scans INTEGER NOT NULL,
    PRIMARY KEY(site, day)
);
