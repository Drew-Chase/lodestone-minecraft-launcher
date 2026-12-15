-- The cloud copy each instance is linked to. An owner's instance pushes to it; a viewer's or editor's instance is a mirror that
-- pulls from it. `role`, `name` and `latest_version_id` are what the API answered last, kept so the Cloud tab shows them before it
-- asks again. `base_version_id` is the version this computer last pushed or pulled, which the next push names as its base.
CREATE TABLE cloud_links (
    instance_id TEXT PRIMARY KEY NOT NULL,
    cloud_id INTEGER NOT NULL,
    role TEXT NOT NULL,
    name TEXT NOT NULL,
    base_version_id INTEGER,
    last_synced_at INTEGER,
    linked_at INTEGER NOT NULL
);
