FROM rust:1.97-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock schema.sql ./
COPY src src
COPY templates templates
COPY static static
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked && cp target/release/kurang-kirim /kurang-kirim

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends tzdata ca-certificates && rm -rf /var/lib/apt/lists/* \
 && useradd -r -u 10001 app && mkdir -p /app/uploads && chown app /app/uploads
WORKDIR /app
COPY --from=build /kurang-kirim /usr/local/bin/kurang-kirim
USER app
EXPOSE 8080
CMD ["kurang-kirim"]
