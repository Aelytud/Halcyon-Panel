<script lang="ts">
  import { AccessManager, PageHeader } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { canManageAccess } from '$lib/state/session.svelte.js';
</script>

<div class="u-main-col">
  <PageHeader
    breadcrumbs={[{ label: 'Cluster & Access' }]}
    title="Access & Authentik groups"
    description="Assign granular server, console, file, and cluster permissions to Authentik group names matched 1:1."
  />

  <div class="u-main-body" style="padding: 0 var(--space-6) var(--space-8)">
    <AccessManager {api} canManage={canManageAccess()} />
  </div>
</div>
