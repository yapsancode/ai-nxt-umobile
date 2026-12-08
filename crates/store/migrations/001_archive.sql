CREATE TABLE IF NOT EXISTS runs (
    id INTEGER PRIMARY KEY,
    local_history INTEGER NOT NULL CHECK(local_history IN (0,1)),
    started_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY,
    run_id INTEGER NOT NULL REFERENCES runs(id),
    seq INTEGER NOT NULL,
    -- NULL is an explicit dashboard reset, not an event with missing data.
    payload TEXT,
    UNIQUE(run_id, seq)
);
CREATE INDEX IF NOT EXISTS events_run ON events(run_id, id);
CREATE TABLE IF NOT EXISTS zone_counts (
    run_id INTEGER NOT NULL REFERENCES runs(id), seq INTEGER NOT NULL, sim_s REAL NOT NULL,
    zone TEXT NOT NULL, payload TEXT NOT NULL CHECK(json_valid(payload)),
    captured_at INTEGER NOT NULL DEFAULT (unixepoch()), PRIMARY KEY(run_id,seq,zone)
);
CREATE TABLE IF NOT EXISTS grid_frames (
    run_id INTEGER NOT NULL REFERENCES runs(id), seq INTEGER NOT NULL, sim_s REAL NOT NULL,
    payload TEXT NOT NULL CHECK(json_valid(payload)), captured_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY(run_id,seq)
);
CREATE INDEX IF NOT EXISTS zone_expiry ON zone_counts(captured_at);
CREATE INDEX IF NOT EXISTS grid_expiry ON grid_frames(captured_at);
