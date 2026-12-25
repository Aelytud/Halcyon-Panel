# syntax=docker/dockerfile:1.7
# Standard Kronos SPA image (identical in every app; source: KronosUI/template/web/Dockerfile).

FROM node:24-alpine AS build
WORKDIR /app
COPY package.json package-lock.json ./
# @aelytud/kronos-ui comes from the KronosUI GitHub release (public tarball URL, no token).
RUN npm ci --no-audit --no-fund
COPY . .
# nginx runs as another user: a picture saved with narrow rights would answer 403.
RUN npm run build && chmod -R a+rX build

FROM nginxinc/nginx-unprivileged:1.29-alpine
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /app/build /usr/share/nginx/html
USER 101
EXPOSE 8080
