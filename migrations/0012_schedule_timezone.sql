-- Schedules run at the time of day of the place they were made in. Existing ones keep running in UTC.
ALTER TABLE schedules ADD COLUMN IF NOT EXISTS timezone TEXT NOT NULL DEFAULT 'UTC';
