# syntax=docker/dockerfile:1.7

FROM node:24-alpine AS builder
WORKDIR /app

COPY package.json package-lock.json* ./
COPY vendor ./vendor
RUN npm ci

COPY . .
RUN npm run build

FROM node:24-alpine AS runner
WORKDIR /app
ENV NODE_ENV=production
ENV HOST=0.0.0.0
ENV PORT=3000

COPY --from=builder --chown=1000:1000 /app/.output ./.output
USER 1000:1000
EXPOSE 3000
CMD ["node", ".output/server/index.mjs"]
