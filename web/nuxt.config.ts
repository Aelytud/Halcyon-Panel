export default defineNuxtConfig({
  extends: ['@aelytud/kronos/nuxt'],
  compatibilityDate: '2025-07-15',
  future: {
    compatibilityVersion: 4
  },
  ssr: false,
  css: ['~/assets/css/halcyon.css'],
  typescript: {
    strict: true
  },
  nitro: {
    devProxy: {
      '/api': {
        target: 'http://127.0.0.1:8080/api',
        changeOrigin: true,
        ws: true
      }
    }
  },
  runtimeConfig: {
    apiProxyTarget: 'http://127.0.0.1:8080',
    public: {
      apiBase: '/api/v1'
    }
  },
  app: {
    head: {
      title: 'Halcyon',
      meta: [
        { name: 'viewport', content: 'width=device-width, initial-scale=1' },
        {
          name: 'description',
          content: 'Kubernetes-native game server & VM orchestration panel'
        }
      ]
    }
  },
  devtools: { enabled: false },
  telemetry: false
})
