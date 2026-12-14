-- Halcyon hosts game servers. Early builds seeded general-purpose VM templates (e.g. vm-ubuntu,
-- KubeVirt/Proxmox); the seeder only upserts, so they stayed in the list after the files were gone.
-- Remove them unless a server still uses one (servers.template_id is ON DELETE RESTRICT).

DELETE FROM templates t
WHERE (
        t.slug IN ('vm-ubuntu', 'ubuntu', 'ubuntu-vm', 'vm-debian', 'debian')
        OR t.parsed_spec -> 'spec' ->> 'runtime' IN ('kubevirt', 'proxmox')
      )
  AND NOT EXISTS (SELECT 1 FROM servers s WHERE s.template_id = t.id);
