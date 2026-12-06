# syntax=docker/dockerfile:1.7
# Standard Kronos SPA image (identical in every app; source: KronosUI/template/web/Dockerfile).

FROM node:24-alpine AS build
WORKDIR /app
COPY package.json package-lock.json ./
# CI pulls @aelytud/kronos-ui from the GitLab npm registry: --secret id=npmrc,src=.npmrc
RUN --mount=type=secret,id=npmrc,target=/root/.npmrc npm ci --no-audit --no-fund
COPY . .
RUN npm run build

FROM nginxinc/nginx-unprivileged:1.29-alpine
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /app/build /usr/share/nginx/html
USER 101
EXPOSE 8080
