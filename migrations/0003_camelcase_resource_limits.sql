-- The API (and the stored JSON) switched to camelCase with the Kronos platform migration.
-- Rename the keys of servers.resource_limits; values and unknown keys are kept.
UPDATE servers
SET resource_limits = (
    SELECT COALESCE(jsonb_object_agg(
        CASE key
            WHEN 'cpu_request' THEN 'cpuRequest'
            WHEN 'memory_request' THEN 'memoryRequest'
            WHEN 'cpu_limit' THEN 'cpuLimit'
            WHEN 'memory_limit' THEN 'memoryLimit'
            ELSE key
        END,
        value
    ), '{}'::jsonb)
    FROM jsonb_each(resource_limits)
)
WHERE resource_limits ?| ARRAY['cpu_request', 'memory_request', 'cpu_limit', 'memory_limit'];
