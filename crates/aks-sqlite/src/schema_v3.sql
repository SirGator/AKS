-- Assign public identities to currently released legacy projections.
UPDATE objects
SET body = json_set(body, '$.projection.release', json_object(
    'id', lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) ||
        '-4' || substr(hex(randomblob(2)), 2) ||
        '-8' || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
    'revision', 1,
    'updated_at', json_extract(body, '$.projection.approved_at'),
    'migrated', json('true')
))
WHERE archived=0 AND released=1 AND json_extract(body, '$.projection.release') IS NULL;

-- Keep the head revision identical to its canonical snapshot.
UPDATE revisions
SET body = objects.body
FROM objects
WHERE revisions.namespace=objects.namespace AND revisions.id=objects.id
    AND revisions.revision=objects.revision AND objects.archived=0 AND objects.released=1;

ALTER TABLE objects ADD COLUMN artifact_id TEXT
    GENERATED ALWAYS AS (json_extract(body, '$.projection.release.id')) VIRTUAL;
ALTER TABLE objects ADD COLUMN artifact_updated_at TEXT
    GENERATED ALWAYS AS (rtrim(json_extract(body, '$.projection.release.updated_at'), 'Z')) VIRTUAL;
CREATE UNIQUE INDEX objects_artifact_id ON objects(namespace, artifact_id)
    WHERE archived=0 AND released=1;
CREATE INDEX objects_recent_artifacts ON objects(namespace, artifact_updated_at DESC, artifact_id)
    WHERE archived=0 AND released=1;
PRAGMA user_version=3;
