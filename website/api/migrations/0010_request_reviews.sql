-- Reviews of change requests: an owner or editor other than the author approves a request or asks for changes. Each
-- reviewer has one standing review per request, and a new one replaces it. A new proposal marks every review of the
-- request stale, since it reviewed files the request no longer holds; the reviewer's next review is current again.
-- Reviews advise the owner, whose merge or close is still the decision.

CREATE TABLE change_request_reviews (
    request_id BIGINT UNSIGNED NOT NULL,
    reviewer_id BIGINT UNSIGNED NOT NULL,
    state VARCHAR(20) NOT NULL,
    body TEXT NULL,
    stale TINYINT(1) NOT NULL DEFAULT 0,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    PRIMARY KEY (request_id, reviewer_id),
    KEY change_request_reviews_reviewer_idx (reviewer_id),
    CONSTRAINT change_request_reviews_request_fk FOREIGN KEY (request_id) REFERENCES change_requests (id) ON DELETE CASCADE,
    CONSTRAINT change_request_reviews_reviewer_fk FOREIGN KEY (reviewer_id) REFERENCES users (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
