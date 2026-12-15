-- Account and plan lifecycle (roadmap 0.4).
--
-- Deletion: a user who asks to delete their account is disabled at once and purged after 30 days, unless they sign in
-- again before then, which restores the account. deletion_purge_at is when the maintenance job purges it.
--
-- Lapse: an owner whose plan no longer gives storage is frozen. owner_lapses records when the maintenance job first saw
-- the lapse, which emails at day 60 and day 83 and deletes the owner's cloud instances at day 90. A row goes away when
-- the owner pays again.

ALTER TABLE users
    ADD COLUMN deletion_requested_at DATETIME(6) NULL,
    ADD COLUMN deletion_purge_at DATETIME(6) NULL,
    ADD KEY users_deletion_purge_idx (deletion_purge_at);

CREATE TABLE owner_lapses (
    user_id BIGINT UNSIGNED NOT NULL,
    lapsed_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    first_notice_at DATETIME(6) NULL,
    final_notice_at DATETIME(6) NULL,
    PRIMARY KEY (user_id),
    KEY owner_lapses_lapsed_idx (lapsed_at),
    CONSTRAINT owner_lapses_user_fk FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
