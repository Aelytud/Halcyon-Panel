import adapter from '@sveltejs/adapter-static';
import { kronosCsp } from '@aelytud/kronos-ui/csp';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';

/** @type {import('@sveltejs/kit').Config} */
const config = {
  preprocess: vitePreprocess(),
  kit: {
    adapter: adapter({ fallback: 'index.html' }),
    // Hashes SvelteKit's inline bootstrap into a <meta> CSP; nginx adds frame-ancestors etc.
    csp: kronosCsp({
      // Game banners not shipped with Halcyon come from Steam (see lib/games.ts).
      'img-src': ['https://cdn.akamai.steamstatic.com']
    })
  }
};

export default config;
