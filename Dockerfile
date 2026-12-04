# syntax=docker/dockerfile:1.7

FROM rust:1.95-bookworm AS builder
WORKDIR /src

# Cache crate downloads separately from workspace sources
COPY Cargo.toml Cargo.lock ./
COPY crates/halcyon-core/Cargo.toml crates/halcyon-core/Cargo.toml
COPY crates/halcyon-runtime/Cargo.toml crates/halcyon-runtime/Cargo.toml
COPY crates/halcyon-server/Cargo.toml crates/halcyon-server/Cargo.toml
RUN cargo fetch --locked

COPY migrations migrations
COPY templates templates
COPY crates crates
RUN cargo build --release --locked --bin halcyon

FROM gcr.io/distroless/cc-debian12:nonroot
WORKDIR /app
COPY --from=builder /src/target/release/halcyon /usr/local/bin/halcyon
COPY --from=builder /src/templates /app/templates
ENV HALCYON_TEMPLATES_DIR=/app/templates
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/halcyon"]
CMD ["serve"]
