# Pure-Rust darkroom container (zero Python, zero Siril, zero GraXpert).
#
# StarNet is NOT in this image: its licence does not allow redistribution. Inside the
# container, `darkroom get-starnet` downloads it from the official site after you read
# and accept its licence, into the /cache volume.
#
# Build:  docker build -t darkroom .
# Run:    docker/darkroom-docker --subs DIR --work DIR -- <darkroom command>   (see docs/docker.md)
#
# The container runs as an unprivileged user. docker/darkroom-docker passes your own uid and
# gid with --user, so files in the work folder are yours; any uid works, because /cache and
# /work are writable by everyone (sticky, like /tmp).

# ---- stage 1: compile the pure-Rust binary
FROM rust:1.86-slim-bookworm AS builder
RUN apt-get update && apt-get install -y --no-install-recommends \
      pkg-config libssl-dev ca-certificates \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY shaders ./shaders
COPY presets ./presets
RUN cargo build --release --locked

# ---- stage 2: minimal runtime image
FROM debian:bookworm-slim
LABEL org.opencontainers.image.title="darkroom" \
      org.opencontainers.image.description="Pure-Rust astrophotography pipeline from the command line." \
      org.opencontainers.image.source="https://github.com/tks98/darkroom" \
      org.opencontainers.image.licenses="GPL-3.0-or-later"
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates libstdc++6 libgomp1 \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /cache /work /subs /darks && chmod 1777 /cache /work \
 && groupadd --gid 1000 darkroom \
 && useradd --uid 1000 --gid 1000 --home-dir /cache --no-create-home --shell /usr/sbin/nologin darkroom

COPY --from=builder /src/target/release/darkroom /usr/local/bin/darkroom
COPY --chmod=0755 docker/entrypoint /usr/local/bin/darkroom-entrypoint
COPY docker/NOTICE /usr/share/doc/darkroom-image/NOTICE

# Everything downloaded at run time (GraXpert ONNX models, SPCC database,
# Gaia XP cache, StarNet after you accept its licence) lives under HOME (/cache).
ENV HOME=/cache
VOLUME /cache
WORKDIR /work
USER 1000:1000
ENTRYPOINT ["darkroom-entrypoint"]
CMD ["--help"]
