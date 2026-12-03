-- UTC timestamps sort chronologically without the trailing Z, including exact seconds.
ALTER TABLE objects ADD COLUMN updated_at TEXT
    GENERATED ALWAYS AS (rtrim(json_extract(body, '$.object.updated_at'), 'Z')) VIRTUAL;

CREATE INDEX objects_active_by_id ON objects(namespace, id) WHERE archived=0;
CREATE INDEX objects_recent ON objects(namespace, updated_at DESC, id) WHERE archived=0;
CREATE INDEX objects_released_recent ON objects(namespace, updated_at DESC, id)
    WHERE archived=0 AND released=1;

PRAGMA user_version=2;
