-- Jars whose metadata could not be read were kept with no mod id. The reader now takes more of them, so they are read again.
DELETE FROM cache_mod_index WHERE mod_id IS NULL;
