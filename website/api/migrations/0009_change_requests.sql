-- Change requests: an editor proposes a full snapshot of an instance, made on top of a base version, and the owner merges
-- it into the main line. A request's files are a manifest like a version's. Comments belong to a request. A request goes
-- with its instance and with its author's account. Links into the version history (the base and the merged version) carry
-- no foreign keys, like the other links between versions.

CREATE TABLE change_requests (
    id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    instance_id BIGINT UNSIGNED NOT NULL,
    author_id BIGINT UNSIGNED NOT NULL,
    title VARCHAR(120) NOT NULL,
    description TEXT NULL,
    status VARCHAR(8) NOT NULL,
    base_version_id BIGINT UNSIGNED NULL,
    minecraft_version VARCHAR(32) NOT NULL,
    loader VARCHAR(16) NOT NULL,
    loader_version VARCHAR(64) NULL,
    file_count INT UNSIGNED NOT NULL,
    total_bytes BIGINT UNSIGNED NOT NULL,
    merged_version_id BIGINT UNSIGNED NULL,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    closed_at DATETIME(6) NULL,
    merged_at DATETIME(6) NULL,
    PRIMARY KEY (id),
    KEY change_requests_instance_idx (instance_id, status, id),
    KEY change_requests_author_idx (author_id),
    CONSTRAINT change_requests_instance_fk FOREIGN KEY (instance_id) REFERENCES instances (id) ON DELETE CASCADE,
    CONSTRAINT change_requests_author_fk FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE change_request_files (
    request_id BIGINT UNSIGNED NOT NULL,
    path VARCHAR(512) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
    sha256 CHAR(64) NOT NULL,
    size BIGINT UNSIGNED NOT NULL,
    mtime_ms BIGINT UNSIGNED NOT NULL,
    PRIMARY KEY (request_id, path),
    KEY change_request_files_sha_idx (sha256),
    CONSTRAINT change_request_files_request_fk FOREIGN KEY (request_id) REFERENCES change_requests (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE change_request_comments (
    id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    request_id BIGINT UNSIGNED NOT NULL,
    author_id BIGINT UNSIGNED NOT NULL,
    body TEXT NOT NULL,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    PRIMARY KEY (id),
    KEY change_request_comments_request_idx (request_id, id),
    CONSTRAINT change_request_comments_request_fk FOREIGN KEY (request_id) REFERENCES change_requests (id) ON DELETE CASCADE,
    CONSTRAINT change_request_comments_author_fk FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
