import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig, loadEnv, type Alias, type PluginOption } from 'vite';

/*
 * Local development (port 5302):
 *   npm run dev       proxies /api to the backend from examples/halcyon.dev.yaml (127.0.0.1:8110)
 *   npm run dev:mock  built-in fake API instead (dev/mock-api.ts), no database or cluster needed
 * Set KRONOS_UI_SRC (e.g. in web/.env.local) to a KronosUI checkout's packages/ui to work against
 * the kit's source with hot reload instead of the released tarball.
 */
function kitAliases(lib: string): Alias[] {
  return [
    { find: /^@aelytud\/kronos-ui$/, replacement: `${lib}/index.ts` },
    { find: /^@aelytud\/kronos-ui\/styles\.css$/, replacement: `${lib}/styles/index.css` },
    { find: /^@aelytud\/kronos-ui\/tailwind\.css$/, replacement: `${lib}/styles/tailwind.css` },
    { find: /^@aelytud\/kronos-ui\/tokens\.css$/, replacement: `${lib}/styles/generated/tokens.css` },
    { find: /^@aelytud\/kronos-ui\/tokens$/, replacement: `${lib}/tokens.ts` }
  ];
}

export default defineConfig(async ({ mode }) => {
  const env = { ...loadEnv(mode, process.cwd(), ''), ...process.env };
  const apiTarget = env.HALCYON_API_TARGET ?? 'http://127.0.0.1:8110';
  const kitLib = env.KRONOS_UI_SRC ? resolve(env.KRONOS_UI_SRC, 'src/lib') : null;
  const kit = kitLib && existsSync(kitLib) ? kitLib : null;

  const plugins: PluginOption[] = [tailwindcss(), sveltekit()];
  if (mode === 'mock') plugins.push((await import('./dev/mock-api')).mockApi());

  return {
    plugins,
    resolve: kit ? { alias: kitAliases(kit), dedupe: ['svelte'] } : undefined,
    server: {
      port: 5302,
      strictPort: true,
      fs: kit ? { allow: ['.', kit] } : undefined,
      proxy: mode === 'mock' ? undefined : { '/api': { target: apiTarget, changeOrigin: true, ws: true } }
    }
  };
});