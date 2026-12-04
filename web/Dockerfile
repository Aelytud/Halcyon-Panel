# syntax=docker/dockerfile:1.7

FROM node:24-alpine AS builder
WORKDIR /app

COPY package.json package-lock.json* ./
# When consuming @aelytud/kronos-ui from GitLab npm Package Registry in CI:
# RUN --mount=type=secret,id=npmrc,target=/root/.npmrc npm ci
RUN npm ci

COPY . .
RUN npm run build

FROM nginxinc/nginx-unprivileged:1.27-alpine AS runner
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=builder /app/build /usr/share/nginx/html

USER 101
EXPOSE 3000
