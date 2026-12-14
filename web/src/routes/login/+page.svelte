<script lang="ts">
  import { LoginPage } from '@aelytud/kronos-ui';
  import { session } from '$lib/state/session.svelte.js';
</script>

<LoginPage {session} appName="Halcyon" logo="/logo.svg" art="terrain" tagline="Game servers for you and your friends." />