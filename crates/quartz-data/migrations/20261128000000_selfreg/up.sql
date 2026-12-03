CREATE TABLE external_sources (
  id                  INTEGER PRIMARY KEY,
  uuid                TEXT NOT NULL UNIQUE CHECK (length(uuid) = 36 AND substr(uuid,9,1) = '-' AND substr(uuid,14,1) = '-' AND substr(uuid,19,1) = '-' AND substr(uuid,24,1) = '-' AND length(replace(uuid,'-','')) = 32 AND replace(uuid,'-','') NOT GLOB '*[^0-9a-f]*'),
  name                TEXT NOT NULL CHECK (length(trim(name)) > 0),
  secret_protected    BLOB,
  key_generation      INTEGER NOT NULL DEFAULT 1 CHECK (typeof(key_generation) = 'integer' AND key_generation >= 1),
  scopes              TEXT NOT NULL CHECK (CASE WHEN json_valid(scopes) THEN json_type(scopes) = 'object' AND json_type(scopes,'$.version') IS 'integer' AND json_extract(scopes,'$.version') > 0 ELSE 0 END),
  rate_limit          TEXT NOT NULL CHECK (CASE WHEN json_valid(rate_limit) THEN json_type(rate_limit) = 'object' AND json_type(rate_limit,'$.version') IS 'integer' AND json_extract(rate_limit,'$.version') > 0 ELSE 0 END),
  enabled             INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
  created_utc_ms      INTEGER NOT NULL,
  rotated_utc_ms      INTEGER,
  last_seen_utc_ms    INTEGER,
  deleted_utc_ms      INTEGER,
  CHECK ((deleted_utc_ms IS NULL AND typeof(secret_protected) = 'blob' AND length(secret_protected) > 0)
      OR (deleted_utc_ms IS NOT NULL AND secret_protected IS NULL AND enabled = 0))
);

CREATE TABLE protocol_objects (
  id                  INTEGER PRIMARY KEY,
  uuid                TEXT NOT NULL UNIQUE CHECK (length(uuid) = 36 AND substr(uuid,9,1) = '-' AND substr(uuid,14,1) = '-' AND substr(uuid,19,1) = '-' AND substr(uuid,24,1) = '-' AND length(replace(uuid,'-','')) = 32 AND replace(uuid,'-','') NOT GLOB '*[^0-9a-f]*'),
  kind                INTEGER NOT NULL CHECK (kind IN (1,2,3)),
  name                TEXT NOT NULL CHECK (length(trim(name)) > 0),
  config              TEXT NOT NULL CHECK (CASE WHEN json_valid(config) THEN json_type(config) = 'object' AND json_type(config,'$.version') IS 'integer' AND json_extract(config,'$.version') > 0 ELSE 0 END),
  parent_id           INTEGER REFERENCES protocol_objects(id),
  created_utc_ms      INTEGER NOT NULL,
  archived            INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0,1)),
  CHECK ((kind = 1 AND parent_id IS NULL) OR (kind = 2 AND parent_id IS NOT NULL) OR kind = 3),
  CHECK (parent_id IS NULL OR parent_id <> id)
);
CREATE INDEX protocol_objects_parent ON protocol_objects(parent_id);

CREATE TABLE protocol_requests (
  uuid                TEXT NOT NULL PRIMARY KEY CHECK (length(uuid) = 36 AND substr(uuid,9,1) = '-' AND substr(uuid,14,1) = '-' AND substr(uuid,19,1) = '-' AND substr(uuid,24,1) = '-' AND length(replace(uuid,'-','')) = 32 AND replace(uuid,'-','') NOT GLOB '*[^0-9a-f]*'),
  request_hash        TEXT NOT NULL CHECK (length(request_hash) = 64 AND request_hash NOT GLOB '*[^0-9a-f]*'),
  receipt             TEXT NOT NULL CHECK (CASE WHEN json_valid(receipt) THEN json_type(receipt) = 'object' AND json_type(receipt,'$.version') IS 'integer' AND json_extract(receipt,'$.version') > 0 ELSE 0 END),
  created_utc_ms      INTEGER NOT NULL,
  external_source_id  INTEGER REFERENCES external_sources(id) ON DELETE SET NULL
) WITHOUT ROWID;
CREATE INDEX protocol_requests_external_source ON protocol_requests(external_source_id);

CREATE TABLE protocol_events (
  id                  INTEGER PRIMARY KEY AUTOINCREMENT,
  uuid                TEXT NOT NULL UNIQUE CHECK (length(uuid) = 36 AND substr(uuid,9,1) = '-' AND substr(uuid,14,1) = '-' AND substr(uuid,19,1) = '-' AND substr(uuid,24,1) = '-' AND length(replace(uuid,'-','')) = 32 AND replace(uuid,'-','') NOT GLOB '*[^0-9a-f]*'),
  request_uuid        TEXT NOT NULL REFERENCES protocol_requests(uuid),
  object_id           INTEGER NOT NULL REFERENCES protocol_objects(id),
  kind                INTEGER NOT NULL CHECK (kind BETWEEN 1 AND 24),
  at_utc_ms           INTEGER NOT NULL,
  created_utc_ms      INTEGER NOT NULL,
  source              INTEGER NOT NULL CHECK (source BETWEEN 1 AND 6),
  external_source_id  INTEGER REFERENCES external_sources(id) ON DELETE SET NULL,
  ref_event_id        INTEGER REFERENCES protocol_events(id) ON DELETE SET NULL,
  logical_date        TEXT,
  payload             TEXT NOT NULL CHECK (CASE WHEN json_valid(payload) THEN json_type(payload) = 'object' AND json_type(payload,'$.version') IS 'integer' AND json_extract(payload,'$.version') > 0 ELSE 0 END),
  CHECK (external_source_id IS NULL OR source = 6),
  CHECK (kind NOT IN (15,16,17,20,21,23,24) OR source = 1),
  CHECK (kind NOT IN (20,24) OR logical_date IS NOT NULL),
  CHECK (logical_date IS NULL OR
    (length(logical_date) = 10 AND logical_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
      AND date(logical_date,'+0 days') IS logical_date))
);
CREATE INDEX protocol_events_object_order ON protocol_events(object_id,id);
CREATE INDEX protocol_events_time ON protocol_events(at_utc_ms,id);
CREATE INDEX protocol_events_request ON protocol_events(request_uuid);
CREATE INDEX protocol_events_external_source ON protocol_events(external_source_id);
CREATE INDEX protocol_events_reference ON protocol_events(ref_event_id);
CREATE UNIQUE INDEX protocol_events_one_policy_lit_per_day
  ON protocol_events(logical_date) WHERE kind = 20;
CREATE UNIQUE INDEX protocol_events_one_policy_settlement_per_day
  ON protocol_events(object_id,logical_date) WHERE kind = 24;

ALTER TABLE rule_sets ADD COLUMN chain_generation INTEGER
  CHECK ((kind = 4 AND chain_id IS NOT NULL AND chain_generation IS NOT NULL AND typeof(chain_generation) = 'integer' AND chain_generation >= 0)
      OR (kind <> 4 AND chain_generation IS NULL));
CREATE UNIQUE INDEX rule_sets_chain_generation
  ON rule_sets(chain_id,chain_generation) WHERE kind = 4;

CREATE TRIGGER protocol_objects_insert_parent
BEFORE INSERT ON protocol_objects
WHEN NEW.parent_id IS NOT NULL
BEGIN
  SELECT RAISE(ABORT,'invalid protocol parent') WHERE NOT EXISTS (
    SELECT 1 FROM protocol_objects WHERE id = NEW.parent_id
      AND ((NEW.kind = 2 AND kind = 1) OR (NEW.kind = 3 AND kind = 3))
  );
END;

CREATE TRIGGER protocol_objects_update_parent
BEFORE UPDATE OF parent_id,kind,id ON protocol_objects
BEGIN
  SELECT RAISE(ABORT,'invalid protocol parent') WHERE NEW.parent_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM protocol_objects WHERE id = NEW.parent_id
      AND ((NEW.kind = 2 AND kind = 1) OR (NEW.kind = 3 AND kind = 3))
  );
  SELECT RAISE(ABORT,'invalid protocol children') WHERE EXISTS (
    SELECT 1 FROM protocol_objects WHERE parent_id = OLD.id
      AND NOT ((kind = 2 AND NEW.kind = 1) OR (kind = 3 AND NEW.kind = 3))
  );
  SELECT RAISE(ABORT,'cyclic protocol tree') WHERE NEW.id IN (
    WITH RECURSIVE ancestors(id,parent_id) AS (
      SELECT id,parent_id FROM protocol_objects WHERE id = NEW.parent_id
      UNION
      SELECT p.id,p.parent_id FROM protocol_objects p JOIN ancestors a ON p.id = a.parent_id
    ) SELECT id FROM ancestors
  );
  SELECT RAISE(ABORT,'invalid precedent owner') WHERE (NEW.kind = 3 OR NEW.id <> OLD.id) AND EXISTS (
    SELECT 1 FROM rule_sets WHERE kind = 4 AND chain_id = OLD.id
  );
END;

CREATE TRIGGER rule_sets_insert_chain
BEFORE INSERT ON rule_sets
WHEN NEW.kind = 4
BEGIN
  SELECT RAISE(ABORT,'invalid precedent owner') WHERE NOT EXISTS (
    SELECT 1 FROM protocol_objects WHERE id = NEW.chain_id AND kind IN (1,2)
  );
END;

CREATE TRIGGER rule_sets_update_chain
BEFORE UPDATE OF kind,chain_id ON rule_sets
WHEN NEW.kind = 4
BEGIN
  SELECT RAISE(ABORT,'invalid precedent owner') WHERE NOT EXISTS (
    SELECT 1 FROM protocol_objects WHERE id = NEW.chain_id AND kind IN (1,2)
  );
END;

CREATE TRIGGER protocol_objects_delete_chain
BEFORE DELETE ON protocol_objects
WHEN EXISTS (SELECT 1 FROM rule_sets WHERE kind = 4 AND chain_id = OLD.id)
BEGIN
  SELECT RAISE(ABORT,'protocol chain has precedents');
END;

INSERT INTO enum_labels (enum_name,code,label) VALUES
  ('protocol_objects.kind', 1, 'chain'),
  ('protocol_objects.kind', 2, 'reservation'),
  ('protocol_objects.kind', 3, 'policy'),
  ('protocol_events.kind', 1, 'chain_created'),
  ('protocol_events.kind', 2, 'chain_updated'),
  ('protocol_events.kind', 3, 'chain_archived'),
  ('protocol_events.kind', 4, 'reservation_created'),
  ('protocol_events.kind', 5, 'reservation_updated'),
  ('protocol_events.kind', 6, 'reservation_archived'),
  ('protocol_events.kind', 7, 'session_started'),
  ('protocol_events.kind', 8, 'session_completed'),
  ('protocol_events.kind', 9, 'session_abandoned'),
  ('protocol_events.kind', 10, 'reservation_made'),
  ('protocol_events.kind', 11, 'reservation_advanced'),
  ('protocol_events.kind', 12, 'reservation_fulfilled'),
  ('protocol_events.kind', 13, 'reservation_expired'),
  ('protocol_events.kind', 14, 'violation_suspected'),
  ('protocol_events.kind', 15, 'judged_fail'),
  ('protocol_events.kind', 16, 'judged_allow'),
  ('protocol_events.kind', 17, 'chain_reset'),
  ('protocol_events.kind', 18, 'policy_created'),
  ('protocol_events.kind', 19, 'policy_updated'),
  ('protocol_events.kind', 20, 'policy_lit'),
  ('protocol_events.kind', 21, 'policies_extinguished'),
  ('protocol_events.kind', 22, 'evidence_recorded'),
  ('protocol_events.kind', 23, 'settlement_deferred'),
  ('protocol_events.kind', 24, 'policy_settled'),
  ('protocol_events.source', 1, 'user'),
  ('protocol_events.source', 2, 'hotkey'),
  ('protocol_events.source', 3, 'tray'),
  ('protocol_events.source', 4, 'cli'),
  ('protocol_events.source', 5, 'monitor'),
  ('protocol_events.source', 6, 'external');
