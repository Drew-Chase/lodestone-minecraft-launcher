-- Each version records the game it runs on (Minecraft version, loader and loader version), the version it was made on top
-- of, an optional message, and the change request it came from (empty for a direct push). Versions written before this
-- migration keep nulls. The new links carry no foreign keys, as latest_version_id does not: they point inside one
-- instance's history, which is deleted with the instance.
--
-- An upload session keeps what its commit will write: its purpose (a version, a new change request, or an update to one)
-- and its details (the game fields, the message, and a request's title, description and base) as JSON.

ALTER TABLE instance_versions
    ADD COLUMN minecraft_version VARCHAR(32) NULL AFTER total_bytes,
    ADD COLUMN loader VARCHAR(16) NULL AFTER minecraft_version,
    ADD COLUMN loader_version VARCHAR(64) NULL AFTER loader,
    ADD COLUMN parent_version_id BIGINT UNSIGNED NULL AFTER loader_version,
    ADD COLUMN message VARCHAR(500) NULL AFTER parent_version_id,
    ADD COLUMN source_request_id BIGINT UNSIGNED NULL AFTER message;

ALTER TABLE upload_sessions
    ADD COLUMN purpose VARCHAR(16) NOT NULL DEFAULT 'version' AFTER status,
    ADD COLUMN details JSON NULL AFTER purpose;
