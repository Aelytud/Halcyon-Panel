# syntax=docker/dockerfile:1.7

FROM rust:1.95-bookworm AS builder
WORKDIR /src

# Cache crate downloads separately from workspace sources
COPY Cargo.toml Cargo.lock ./
COPY crates/alekto-core/Cargo.toml crates/alekto-core/Cargo.toml
COPY crates/alekto-runtime/Cargo.toml crates/alekto-runtime/Cargo.toml
COPY crates/alekto-server/Cargo.toml crates/alekto-server/Cargo.toml
RUN cargo fetch --locked

COPY migrations migrations
COPY templates templates
COPY crates crates
RUN cargo build --release --locked --bin alekto

FROM gcr.io/distroless/cc-debian12:nonroot
WORKDIR /app
COPY --from=builder /src/target/release/alekto /usr/local/bin/alekto
COPY --from=builder /src/templates /app/templates
ENV ALEKTO_TEMPLATES_DIR=/app/templates
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/alekto"]
CMD ["serve"]
