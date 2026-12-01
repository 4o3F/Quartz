CREATE TABLE protocol_events_protection (
  id                  INTEGER PRIMARY KEY AUTOINCREMENT,
  uuid                TEXT NOT NULL UNIQUE CHECK (length(uuid) = 36 AND substr(uuid,9,1) = '-' AND substr(uuid,14,1) = '-' AND substr(uuid,19,1) = '-' AND substr(uuid,24,1) = '-' AND length(replace(uuid,'-','')) = 32 AND replace(uuid,'-','') NOT GLOB '*[^0-9a-f]*'),
  request_uuid        TEXT NOT NULL REFERENCES protocol_requests(uuid),
  object_id           INTEGER NOT NULL REFERENCES protocol_objects(id),
  kind                INTEGER NOT NULL CHECK (kind BETWEEN 1 AND 29),
  at_utc_ms           INTEGER NOT NULL,
  created_utc_ms      INTEGER NOT NULL,
  source              INTEGER NOT NULL CHECK (source BETWEEN 1 AND 6),
  external_source_id  INTEGER REFERENCES external_sources(id) ON DELETE SET NULL,
  ref_event_id        INTEGER REFERENCES protocol_events_protection(id) ON DELETE SET NULL,
  logical_date        TEXT,
  payload             TEXT NOT NULL CHECK (CASE WHEN json_valid(payload) THEN json_type(payload) = 'object' AND json_type(payload,'$.version') IS 'integer' AND json_extract(payload,'$.version') > 0 ELSE 0 END),
  CHECK (external_source_id IS NULL OR source = 6),
  CHECK (kind NOT IN (15,16,17,20,21,23,24,25,26,27,28,29) OR source = 1),
  CHECK (kind NOT IN (20,24,26,27,28,29) OR logical_date IS NOT NULL),
  CHECK (logical_date IS NULL OR
    (length(logical_date) = 10 AND logical_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
      AND date(logical_date,'+0 days') IS logical_date))
);

INSERT INTO protocol_events_protection SELECT * FROM protocol_events;
INSERT INTO sqlite_sequence(name,seq)
  SELECT 'protocol_events_protection',seq FROM sqlite_sequence
  WHERE name='protocol_events' AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name='protocol_events_protection');
UPDATE sqlite_sequence SET seq=max(seq,coalesce((SELECT seq FROM sqlite_sequence WHERE name='protocol_events'),0))
  WHERE name='protocol_events_protection';
DROP TABLE protocol_events;
ALTER TABLE protocol_events_protection RENAME TO protocol_events;

CREATE INDEX protocol_events_object_order ON protocol_events(object_id,id);
CREATE INDEX protocol_events_time ON protocol_events(at_utc_ms,id);
CREATE INDEX protocol_events_request ON protocol_events(request_uuid);
CREATE INDEX protocol_events_external_source ON protocol_events(external_source_id);
CREATE INDEX protocol_events_reference ON protocol_events(ref_event_id);
CREATE UNIQUE INDEX protocol_events_one_policy_lit_per_day
  ON protocol_events(logical_date) WHERE kind = 20;
CREATE UNIQUE INDEX protocol_events_one_policy_settlement_per_day
  ON protocol_events(object_id,logical_date) WHERE kind IN (24,29);

CREATE UNIQUE INDEX protocol_events_one_policy_strength_per_day
  ON protocol_events(object_id,logical_date) WHERE kind = 26;

INSERT INTO enum_labels(enum_name,code,label) VALUES
 ('protocol_events.kind',26,'policy_strengthened'),
 ('protocol_events.kind',27,'policy_frozen'),
 ('protocol_events.kind',28,'policy_unfrozen'),
 ('protocol_events.kind',29,'policy_strength_reset');
