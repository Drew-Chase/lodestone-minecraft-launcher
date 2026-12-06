-- Modgrade's answers, one per value asked about (`sha1:<hash>`, `modrinth:<id>`, `curseforge:<id>`), so the Mods tab shows a
-- mod's security result at once and asks Modgrade again only after it refreshes its data (every two hours). `answer` is the
-- answer's JSON as Modgrade gave it. It is a cache: Clear cache empties it, and the next look at the Mods tab fills it again.
CREATE TABLE cache_modgrade (
    query TEXT PRIMARY KEY NOT NULL,
    answer TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);
