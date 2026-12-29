-- LC-99: photos of an older build can show another performer of the work. This table only
-- keeps copies of public pictures, so all go and the next run reads them again.
DELETE FROM library_actor_photos;
