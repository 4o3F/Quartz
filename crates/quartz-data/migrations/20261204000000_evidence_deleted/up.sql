ALTER TABLE protocol_events ADD COLUMN evidence_deleted INTEGER NOT NULL DEFAULT 0 CHECK (evidence_deleted IN (0, 1));

UPDATE protocol_events
SET evidence_deleted = CASE WHEN json_type(payload, '$.evidence_deleted') = 'true' THEN 1 ELSE 0 END,
    payload = json_remove(payload, '$.evidence_deleted')
WHERE json_type(payload, '$.evidence_deleted') IS NOT NULL;
