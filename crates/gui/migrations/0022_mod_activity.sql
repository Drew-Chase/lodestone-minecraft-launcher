-- What each mod touched while a game ran with Monitor mod activity on: one row per mod, run and distinct access. `mod_key`
-- is the id the mod's jar declares, or its file stem when it declares none, so a log follows a mod through updates and
-- switches. `via` names the mod the access went through when this mod only called into it, and is empty when the mod made
-- the access itself. Times are milliseconds since the Unix epoch. The risk of each row is worked out when it is shown, so a
-- change to the rules applies to old runs too.
CREATE TABLE mod_activity (
    instance_id TEXT NOT NULL,
    run_started_at INTEGER NOT NULL,
    mod_key TEXT NOT NULL,
    jar TEXT NOT NULL,
    via TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL,
    operation TEXT NOT NULL,
    target TEXT NOT NULL,
    count INTEGER NOT NULL,
    first_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    PRIMARY KEY (instance_id, run_started_at, mod_key, via, kind, operation, target)
);

CREATE INDEX mod_activity_by_mod ON mod_activity (instance_id, mod_key);
