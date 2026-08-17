PRAGMA foreign_keys = ON;

CREATE TABLE flows (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    schema_version INTEGER NOT NULL,
    definition_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TABLE nodes (
    id TEXT PRIMARY KEY NOT NULL,
    flow_id TEXT NOT NULL REFERENCES flows(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    label TEXT NOT NULL,
    config_json TEXT NOT NULL,
    position_x REAL NOT NULL,
    position_y REAL NOT NULL
) STRICT;

CREATE INDEX nodes_flow_id_idx ON nodes(flow_id);

CREATE TABLE edges (
    id TEXT PRIMARY KEY NOT NULL,
    flow_id TEXT NOT NULL REFERENCES flows(id) ON DELETE CASCADE,
    source_node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    target_node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    config_json TEXT NOT NULL
) STRICT;

CREATE INDEX edges_flow_id_idx ON edges(flow_id);

CREATE TABLE runs (
    id TEXT PRIMARY KEY NOT NULL,
    flow_id TEXT NOT NULL REFERENCES flows(id),
    status TEXT NOT NULL CHECK (status IN ('idle', 'running', 'paused', 'awaiting_human', 'done', 'failed', 'aborted')),
    started_at TEXT NOT NULL,
    finished_at TEXT,
    budget_json TEXT NOT NULL
) STRICT;

CREATE INDEX runs_flow_id_idx ON runs(flow_id);
CREATE INDEX runs_status_idx ON runs(status);

CREATE TABLE steps (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    node_id TEXT NOT NULL REFERENCES nodes(id),
    step_index INTEGER NOT NULL,
    prompt_sent TEXT NOT NULL,
    transcript_path TEXT,
    snapshot_before TEXT,
    snapshot_after TEXT,
    supervisor_verdict_json TEXT,
    status TEXT NOT NULL CHECK (status IN ('running', 'passed', 'needs_fix', 'failed')),
    duration_ms INTEGER NOT NULL DEFAULT 0,
    inferred_completion INTEGER NOT NULL DEFAULT 0 CHECK (inferred_completion IN (0, 1)),
    UNIQUE (run_id, step_index)
) STRICT;

CREATE INDEX steps_run_id_idx ON steps(run_id);

CREATE TABLE events (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT,
    sequence INTEGER NOT NULL,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    occurred_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (run_id, sequence)
) STRICT;

CREATE INDEX events_run_sequence_idx ON events(run_id, sequence);
CREATE INDEX events_occurred_at_idx ON events(occurred_at);

CREATE TRIGGER events_are_append_only_update
BEFORE UPDATE ON events
BEGIN
    SELECT RAISE(ABORT, 'events are append-only');
END;

CREATE TRIGGER events_are_append_only_delete
BEFORE DELETE ON events
BEGIN
    SELECT RAISE(ABORT, 'events are append-only');
END;

